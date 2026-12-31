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
# Every gate here runs as on a Mac, where a pull request no other computer asked about needs no walk; the checks of the
# walk say otherwise themselves.
gate.mac_walk.host_tests.MAC = True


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
# A slow e2e workflow's final-run status is deferred()'s, never CI's pending; only a pending one defers. A workflow its
# paths didn't start leaves no status, so it defers nothing.
pending_final = {"__typename": "StatusContext", "context": "final run: Android e2e", "state": "PENDING"}
done_final = {**pending_final, "context": "final run: Desktop e2e", "state": "SUCCESS"}
assert gate.ci([ok, skipped, pending_final, done_final]) == ("pass", [])
assert gate.deferred([ok, skipped, pending_final, done_final, vercel]) == ["Android e2e"]
assert gate.deferred([ok, done_final]) == []
assert gate.deferred([ok, {**vercel, "state": "PENDING"}]) == []
# Nor is the Mac's walk (tools/mac-walk.py) CI's: `mac` holds it, by the state it has on each commit.
walk = {"__typename": "StatusContext", "context": gate.mac_walk.CONTEXT, "state": "PENDING"}
assert gate.ci([ok, walk]) == ("pass", []) == gate.ci([ok, {**walk, "state": "SUCCESS"}])


def walked(sha, state=None, others=False):
    """A commit as the gate reads it: with the walk's status, only `others`, or none at all."""
    return {"commit": {"oid": sha, "status": {"context": {"state": state} if state else None} if state or others else None}}


assert gate.walks([walked(old, "SUCCESS"), walked(head, others=True), walked("c" * 40)]) == {old: "SUCCESS"}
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

# PR validation reads the title and description its event carried (#1503: failed, the description fixed, passed, and the
# gate stayed red until the next push): its newest run on the head is the answer, also over an older one rerun after it.
def validation(run, conclusion, done, name="validation"):
    return prove_run(run, conclusion, done, name=name, workflow="PR validation")


for conclusion in sorted(gate.FAILED):
    old = validation(51187048687, conclusion, "31:20")
    assert gate.ci([old]) == ("fail", ["validation"]), conclusion
    assert gate.ci([old, validation(51189042537, "SUCCESS", "53:10")]) == ("pass", []), conclusion
    assert gate.ci([{**old, "completedAt": "2026-12-15T04:59:00Z"}, validation(51189042537, "SUCCESS", "53:10")]) == ("pass", []), conclusion
    # A newer run that failed is red, whatever an older one said; one still going is waited for.
    assert gate.ci([validation(51187048687, "SUCCESS", "31:20"), validation(51189042537, conclusion, "53:10")]) == ("fail", ["validation"]), conclusion
    assert gate.ci([old, validation(51189042537, "", "53:10")])[0] == "pending", conclusion
    # Another job's success says nothing about this one.
    assert gate.ci([old, validation(51189042537, "SUCCESS", "53:10", name="outside-files")]) == ("fail", ["validation"]), conclusion
# The repository lint reads the description too (its `manual-behind` takes a reason there).
lint = prove_run(1, "FAILURE", "31:20", name="lint", workflow="Repository lint")
assert gate.ci([lint]) == ("fail", ["lint"])
assert gate.ci([lint, prove_run(2, "SUCCESS", "31:40", name="lint", workflow="Repository lint")]) == ("pass", [])
assert gate.ci([lint, prove_run(2, "FAILURE", "31:40", name="lint", workflow="Repository lint")]) == ("fail", ["lint", "lint"])
# The newest run's three jobs after a cancelled one: `to-dev` is skipped on every pull request but Dependabot's into main.
jobs = ("validation", "outside-files", "to-dev")
assert gate.ci([validation(1, "CANCELLED", "31:20", name=n) for n in jobs]
               + [validation(2, "SKIPPED" if n == "to-dev" else "SUCCESS", "31:40", name=n) for n in jobs], {2}) == ("pass", [])

# A release pull request needs the iPhone's macOS checks and the upstream agent check passed; one into dev never waits for them.
kit = {"__typename": "CheckRun", "workflowName": "iOS Kit", "name": "test", "status": "COMPLETED", "conclusion": "SUCCESS"}
shards = [{**kit, "workflowName": "iOS e2e", "name": f"iPhone simulator · {i} of 3"} for i in (1, 2, 3)]
reconnect = {**kit, "workflowName": "iOS e2e", "name": "iphone-reconnect"}
agents = {**kit, "workflowName": "agent-upstream", "name": "check"}
cursor = {**agents, "name": "cursor"}
assert gate.missing([ok], "dev") == []
assert gate.missing([ok, kit, *shards, agents, cursor], "main") == ["iOS e2e / iphone-reconnect"]
assert gate.missing([kit, *shards, {**reconnect, "conclusion": "SKIPPED"}, agents, cursor], "main") == ["iOS e2e / iphone-reconnect"]
assert gate.missing([kit, *shards, reconnect, agents, cursor], "main") == []
# The agent check runs on the release branch's push, not on every release PR's paths: never run, skipped or still
# running, the release waits for it.
assert gate.missing([kit, *shards, reconnect, cursor], "main") == ["agent-upstream / check"]
assert gate.missing([kit, *shards, reconnect, agents], "main") == ["agent-upstream / cursor"]
assert gate.missing([kit, *shards, reconnect, {**agents, "conclusion": "SKIPPED"}, cursor], "main") == ["agent-upstream / check"]
assert gate.missing([kit, *shards, reconnect, {**agents, "status": "IN_PROGRESS", "conclusion": None}, cursor], "main") == [
    "agent-upstream / check"]
# Every shard the names count must pass; none started yet is the job missing.
running = {**shards[1], "status": "IN_PROGRESS", "conclusion": None}
assert gate.missing([kit, shards[0], running, shards[2], reconnect, agents, cursor], "main") == ["iOS e2e / iPhone simulator · 2 of 3"]
assert gate.missing([kit, shards[0], reconnect, agents, cursor], "main") == ["iOS e2e / iPhone simulator · 2 of 3",
                                                                     "iOS e2e / iPhone simulator · 3 of 3"]
assert gate.missing([kit, reconnect, agents, cursor], "main") == ["iOS e2e / iPhone simulator"]
# The same name in another workflow doesn't count.
assert gate.missing([kit, *[{**s, "workflowName": "Other"} for s in shards], reconnect, agents, cursor], "main") == [
    "iOS e2e / iPhone simulator"]

# A fix into dev needs its Prove check; only its `proven` job, on a PR that leaves the check alone, counts as proof.
prove = {**kit, "workflowName": "Prove", "name": "prove"}
proof = {**kit, "workflowName": "Prove", "name": "proven"}
assert gate.missing([], "dev", "fix(host): x") == ["Prove / prove"]
assert gate.missing([{**prove, "conclusion": "SKIPPED"}], "dev", "fix: x") == ["Prove / prove"]
assert gate.missing([prove], "dev", "Fix(ios)!: x") == []
assert gate.missing([], "dev", "feat(host): fix x") == []

# iPhone Swift, or the rules it is held against, needs the check that applies them; nothing else waits for it.
rules = {**kit, "workflowName": "iOS lint", "name": "swiftlint"}
for path in ("apps/ios/App/Push.swift", "apps/ios/Kit/Sources/CodyncUI/Browser/BrowserManager.swift", "apps/ios/.swiftlint.yml"):
    assert gate.missing([ok], "dev", "feat(ios): x", [path]) == ["iOS lint / swiftlint"], path
    assert gate.missing([rules], "dev", "feat(ios): x", [path]) == [], path
assert gate.missing([{**rules, "conclusion": "SKIPPED"}], "dev", "fix(ios): x", ["apps/ios/App/Push.swift"]) == [
    "Prove / prove", "iOS lint / swiftlint"]
assert gate.missing([], "dev", "feat(ios): x", ["apps/ios/WhatsNew.md", "apps/screen-macos/Screen.swift", "tools/swiftlint/run.mjs"]) == []
# A change to the host needs its push's two lints. The label ready-to-merge, put on by hand while that run went, cancelled
# it and started one that skips them: every check counts as passed, and the gate still waits for a head they pass on.
lints = [{**kit, "workflowName": "codync-host", "name": name} for name in ("lint", "lint for Windows")]
of_run = lambda run, conclusion, checks: [{**c, "conclusion": conclusion, "completedAt": f"2026-12-31T10:0{run}:00Z",
                                           "detailsUrl": f"https://github.com/x/y/actions/runs/{run}/job/1"} for c in checks]
pushed, labelled = of_run(1, "SUCCESS", lints), of_run(2, "SKIPPED", lints)
by_hand = [*of_run(1, "CANCELLED", lints), *labelled, *of_run(2, "SUCCESS", [{**lints[0], "name": "test"}])]
assert gate.ci(by_hand, {2}) == ("pass", [])
for path in ("host/src/hub.rs", ".github/workflows/host.yml"):
    assert gate.missing(by_hand, "dev", "feat(host): x", [path]) == ["codync-host / lint", "codync-host / lint for Windows"], path
    assert gate.missing([*pushed, *labelled], "dev", "feat(host): x", [path]) == [], path
assert gate.missing([], "dev", "feat(ios): x", ["apps/ios/Kit/Sources/CodyncKit/Resources/Languages/de.json"]) == []
# Each of these workflows has that name and job, and starts for every file that asks for it: the gate never waits for a
# check that doesn't come.
flows = {text.split("\n", 1)[0].removeprefix("name: "): text for text in (
    path.read_text() for path in (pathlib.Path(__file__).resolve().parent.parent / ".github/workflows").glob("*.yml"))}
for (workflow, job), globs in gate.PATH_CHECKS.items():
    trigger, jobs = flows[workflow].split("\njobs:\n")
    assert f"\n{jobs}".count(f"\n  {job}:\n") + jobs.count(f"\n    name: {job}\n") == 1, (workflow, job)
    starts_for = trigger.split("  pull_request:\n", 1)[1].split("paths: [", 1)[1].split("]", 1)[0]
    for glob in globs:
        assert any(f'"{glob.replace("/*", deep)}"' in starts_for for deep in ("/**/*", "/**")), (workflow, glob)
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
# The Claude review's threads, exactly as tools/claude-review.py writes them: a P1 ends fixed or shown wrong; a P2 and
# a pre-existing bug (not the change's) hold the merge until each has a reply, the fix or why not, and is resolved. Its
# nits are no thread but lines of the review that marks the commit, which the gate never reads, so they hold no merge.
spec = importlib.util.spec_from_file_location("review", pathlib.Path(__file__).with_name("claude-review.py"))
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)
claude = lambda severity: review.text({"severity": severity, "trigger": "t", "body": "b"})
assert why(thread(claude("P1"), (ME, "won't fix, rare"), by="github-actions"))[0].startswith("no reply starting")
assert why(thread(claude("pre_existing"), (ME, "filed #1"), by="github-actions")) == []
assert why(thread(claude("P2"), (ME, "stays: the host answers within a second, a.rs:9"), by="github-actions")) == []
assert [f["severity"] for f in gate.unhandled([thread(claude(s), by="github-actions") for s in ("pre_existing", "P2", "P1")], [])] == ["P1", "P2", "P2"]
nits = review.summary([{"severity": "nit", "path": "a.rs", "line": 9, "trigger": "t", "body": "b"}], "a" * 40, "x", 1)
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


# Screens CI found changed are named until a person says why these very changes were made; the newest pictures count.
CI_USER = "github-actions[bot]"
listed = comment("<!-- ui-screenshots desktop:0123456789ab android:ba9876543210 -->\n### Desktop", CI_USER)
assert gate.unexplained([]) == [] == gate.unexplained([comment("<!-- ui-screenshots -->\nNo screen changed.", CI_USER)])
assert gate.unexplained([listed]) == ["android", "desktop"]
assert gate.unexplained([listed, comment("<!-- ui-screenshots-explained desktop:0123456789ab -->\nWhy", ME)]) == ["android"]
assert gate.unexplained([listed, comment("<!-- ui-screenshots-explained desktop:aaaaaaaaaaaa android:ba9876543210 -->", ME)]) == ["desktop"]
assert gate.unexplained([comment(listed["body"], ME), listed, comment("<!-- ui-screenshots-explained desktop:0123456789ab -->", CI_USER)]) == ["android", "desktop"]
assert gate.unexplained([comment("quoted: <!-- ui-screenshots desktop:0123456789ab -->", CI_USER)]) == []


def codex(status, login="chatgpt-codex-connector[bot]"):
    return comment('<!-- codex-review-state:v1 {"code_review":{"status":"%s"}} -->' % status, login)


# Codex has reported once its own summary says its review ended; silence and others' comments are not a report.
assert gate.codex_pending([codex("running")])
assert gate.codex_pending([])
assert gate.codex_pending([codex("completed", "someone")])
assert not gate.codex_pending([codex("running"), codex("completed")])
assert not gate.codex_pending([codex("failed")])

now = datetime.datetime(2026, 1, 1, 12, tzinfo=datetime.timezone.utc)
assert gate.waited_out("2026-01-01T11:00:00Z", now)
assert not gate.waited_out("2026-01-01T11:45:00Z", now)
assert not gate.waited_out(None, now)

# Sensitive paths need 5/5 into dev; a release into main keeps 4/5.
for path in (".github/workflows/host.yml", "host/crates/agent/.github/workflows/ci.yml", "cloud/src/index.ts",
             "relay/src/fcm.ts", "host/src/remote/crypto.rs", "apps/desktop/src/main/channel/crypto.ts",
             "apps/ios/Kit/Sources/CodyncKit/Client/RelayCrypto.swift", "host/src/agent/auth/proxied.rs",
             "host/crates/agent/src/acp/auth.rs", "host/src/market/oauth/device.rs", "host/src/market/vault.rs",
             "tools/pr-gate.py", "tools/mac-walk.py", "tools/host-tests.py", "tools/untrusted-vm.py", "tools/pr-security-scan.py", "docs/guides/security-check.md", "docs/guides/security-check/outside-code.md",
             "tools/security-scan.py", "tools/swift-plugins.json", "tools/trust-swift-plugins.py", "tools/semgrep/capabilities.yml", ".semgrepignore", ".gitleaks.toml",
             ".env.production.example", "apps/ios/NotificationService/NotificationService.swift", ".greptile/config.json", "REVIEW.md",
             "apps/android/core/src/main/kotlin/com/codync/android/core/EncryptedChannel.kt"):
    assert gate.sensitive([path]) == [path], path
assert gate.sensitive(["host/src/hub.rs", "apps/desktop/src/renderer/views/Chat.tsx", "docs/guides/development.md",
                       "AGENTS.md", ".github/pull_request_template.md", "host/REVIEW.md"]) == []
assert gate.min_score("dev", ["cloud/x"]) == 5
assert gate.min_score("dev", []) == 4
assert gate.min_score("main", ["cloud/x"]) == 4

base = {"head_moved": False, "mergeable": "MERGEABLE", "ci": "pass", "running": [], "awaiting_approval": [], "missing": [],
        "approved": [], "proven": False, "require_proven": False, "require_score": False, "greptile": {"score": 4, "commit": head, "current": True, "out_of_credits": None}, "min_score": 4, "unhandled": [],
        "codex_pending": False, "waited_out": False, "title_problems": [], "base_problem": None, "deferred": [], "labeled": False, "mac": [], "final": False}


def decided(**change):
    s = {**base, **change}
    s["greptile"] = {"out_of_credits": None, **s["greptile"]}
    gate.judge(s)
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
# Out of credits, the score isn't needed; everything else still is, a release's own checks included.
out = {"reason": "credits_used_up", "url": "u", "since": "2026-12-20T12:18:22Z"}
unscored = {**missing_review, "out_of_credits": out}
assert decided(greptile=unscored) == (True, True, 0)
assert decided(greptile=unscored, missing=["iOS Kit / test"]) == (False, False, 2)
# A merge no reviewer of ours reads first asks for the score itself: settled as not ready without it, ready with it.
assert decided(greptile=unscored, require_score=True) == (False, True, 1)
assert gate.holding({**base, "greptile": unscored, "require_score": True}) == "score"
assert decided(require_score=True) == (True, True, 0)
assert decided(greptile=unscored, codex_pending=True) == (False, False, 2)
assert decided(greptile=unscored, unhandled=[{"why": "no reply"}]) == (False, True, 1)
assert decided(greptile=unscored, missing=["Prove / prove"]) == (False, False, 2)
assert decided(greptile=unscored, ci="fail") == (False, True, 1)
assert decided(greptile=unscored, ci="pending") == (False, False, 2)
assert decided(greptile=unscored, mergeable="CONFLICTING") == (False, True, 1)
# A score for this head always decides, a low one too.
assert decided(greptile={**unscored, "score": 3, "commit": head, "current": True}) == (False, True, 1)
# A red check settles only once every run and reviewer is in; a conflict or a moved head, at once.
assert decided(ci="fail", running=[3]) == (False, False, 2)
assert decided(ci="fail", codex_pending=True) == (False, False, 2)
assert decided(ci="fail", greptile=missing_review) == (False, False, 2)
assert decided(ci="fail", greptile=missing_review, waited_out=True) == (False, True, 1)
assert decided(mergeable="CONFLICTING", ci="pending", codex_pending=True) == (False, True, 1)
# A call that just approved fork runs is never ready: those runs haven't started.
assert decided(approved=[1, 2]) == (False, False, 2)
assert decided(running=[3]) == (False, False, 2)
# Fork runs nobody approved never start: exit 5 says to security-check the head and approve it, not to wait.
assert decided(awaiting_approval=[3]) == (False, False, 5)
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
# A slow e2e workflow that deferred its jobs holds the merge: exit 6 asks for the final run once all else passes,
# never before, and once labeled the gate waits for the runs that label starts (docs/guides/pr-loops.md#the-outer-loop-final-gate).
assert decided(deferred=["Android e2e"]) == (False, True, 6)
assert decided(deferred=["Android e2e"], unhandled=[{"why": "no reply"}]) == (False, True, 1)
assert decided(deferred=["Android e2e"], ci="fail") == (False, True, 1)
assert decided(deferred=["Android e2e"], running=[3]) == (False, False, 2)
assert decided(deferred=["Android e2e"], codex_pending=True) == (False, False, 2)
assert decided(deferred=["Android e2e"], labeled=True) == (False, False, 2)
# Labeled, a later push runs the slow jobs at once: no status is left pending, and the gate reads them as any check.
assert decided(labeled=True) == (True, True, 0)
assert decided(labeled=True, ci="fail") == (False, True, 1)
# Code only a Mac builds, not walked on one yet: the inner loop is done without that walk, and the final gate says it needs
# it (7), whether the slow jobs have run or not. Whatever else is still out or red comes first.
swift = ["apps/ios/App/CodyncApp.swift"]
assert decided(mac=swift) == (False, True, 6) == decided(mac=swift, deferred=["Android e2e"])
assert decided(mac=swift, final=True) == (False, True, 7) == decided(mac=swift, final=True, deferred=["Android e2e"])
assert decided(mac=swift, final=True, labeled=True) == (False, True, 7)
assert decided(mac=swift, final=True, ci="fail") == (False, True, 1)
assert decided(mac=swift, final=True, deferred=["Android e2e"], labeled=True) == (False, False, 2)
assert gate.exit_code({"pr": 1, "error": "HTTP 502"}) == 3


def steps(*failed_first):
    return [{"name": "Set up job", "conclusion": "success"}, *({"name": n, "conclusion": "failure"} for n in failed_first)]


def note(message, title="", level="failure"):
    return {"annotation_level": level, "title": title, "message": message}


exit1 = note("Process completed with exit code 1.")
# A job that stopped downloading or installing, before its tests ran, is infrastructure: a rerun may clear it.
for name in ("Set up job", "Install the emulator and system image", "Install Maestro", "Install the stand-ins' tools",
             "Run actions/checkout@v4", "Run actions/download-artifact@v4", "Run android-actions/setup-android@9fc6c4e",
             "Run gradle/actions/setup-gradle@ed40850", "Run sdkmanager \"platforms;android-37.2\"",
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
assert gate.kind(steps("Run the specs"), [exit1]) == "test"  # desktop-e2e.yml's shards and burn-in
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


# --final labels a pull request that passes but for its deferred final run, once; without it the gate only says so.
def final_gh(labels, posted, rollup=None, commits=(), files={"tools/x.py": "modified"}):
    def fake(*args):
        if args[:2] == ("pr", "view"):
            return {"headRefOid": head, "headRefName": "feat/x", "baseRefName": "dev", "title": "feat(host): keep x", "mergeable": "MERGEABLE",
                    "labels": [{"name": n} for n in labels],
                    "statusCheckRollup": rollup or [{**ok, "workflowName": "codync-host"}, pending_final]}
        if args[:3] == ("api", "-X", "POST"):
            posted.append(args[3:])
            return {}
        if args[0] == "api" and "actions/runs?head_sha=" in args[1]:
            return [{"id": 1, "name": "codync-host", "status": "completed", "conclusion": "success",
                     "created_at": "2026-12-20T00:00:00Z", "run_attempt": 1, "event": "push", "head_branch": "dev"}]
        if args[:2] == ("api", "--paginate") and "/comments" in args[3]:
            return [[summary(5, head), codex("completed")]]
        if args[:2] == ("api", "graphql"):
            return [{"data": {"repository": {"pullRequest": {"timelineItems": {"nodes": []}, "rebased": {"nodes": []}, "commits": {"nodes": list(commits)},
                                                          "reviewThreads": {"nodes": []}}}}}]
        if args[:2] == ("api", "--paginate") and "/files" in args[3]:
            return [[{"filename": name, "status": status} for name, status in files.items()]]
        raise AssertionError(args)
    return fake


posted = []
gate.gh = final_gh([], posted)
assert gate.exit_code(gate.state(1, None)) == 6 and posted == []
s = gate.state(1, None, final=True)
assert posted == [("repos/leepokai/Codync/issues/1/labels", "-f", "labels[]=ready-to-merge")], posted
assert s["labeled"] and gate.exit_code(s) == 2
posted.clear()
# The pre-push hook's read sees the same: nothing at work on a head that waits only for its final run.
gate.gh = final_gh([], posted)
read = gate.state(1, None)
assert read["deferred"] == ["Android e2e"] and not gate.busy(read) and posted == []
gate.gh = final_gh(["ready-to-merge"], posted)
assert gate.exit_code(gate.state(1, None, final=True)) == 2 and posted == []
# The final run's status went green but no slow job ran: the gate fails it, never passes it.
host_ok = {**ok, "workflowName": "codync-host"}
ran = {**pending_final, "state": "SUCCESS", "targetUrl": "https://github.com/leepokai/Codync/actions/runs/70"}
in_run = {"detailsUrl": "https://github.com/leepokai/Codync/actions/runs/70/job/71"}
gate.gh = final_gh(["ready-to-merge"], posted, [host_ok, ran, {**ok, **in_run, "workflowName": "Android e2e", "name": "final / decide"}])
s = gate.state(1, None)
assert s["ci"] == "fail" and s["failing"] == ["final run: Android e2e (no slow job ran)"] and not s["ready"], s
gate.gh = final_gh(["ready-to-merge"], posted, [host_ok, ran, {**ok, **in_run, "workflowName": "Android e2e", "name": "flows"}])
assert gate.exit_code(gate.state(1, None)) == 0
# The iPhone's lint is waited for as long as the change leaves a Swift file behind, not for one it only deletes.
gate.gh = final_gh([], posted, [host_ok], files={"apps/ios/App/Push.swift": "renamed", "docs/a.md": "modified"})
s = gate.state(1, None)
assert s["missing"] == ["iOS lint / swiftlint"] and gate.exit_code(s) == 2, s
gate.gh = final_gh([], posted, [host_ok], files={"apps/ios/App/Push.swift": "removed"})
assert gate.exit_code(gate.state(1, None)) == 0

# A change that waits for a Mac's walk starts its final run, once, and says so at once: both run side by side. Named the
# head, the gate leaves the walk's status pending on it, once: a gate run on a Mac, which asks for nothing by itself,
# reads it there.
asked, statuses, before = [], [], "b" * 40
real_waiting, gate.mac_walk.waiting = gate.mac_walk.waiting, lambda sha, walks: asked.append((sha, walks)) or swift
gate.mac_walk.run = lambda *command: statuses.append(command) or ""
gate.gh = final_gh([], posted, commits=[walked(before, "SUCCESS"), walked(head, others=True)])
s = gate.state(1, None, final=True)
assert gate.exit_code(s) == 7 and s["labeled"] and len(posted) == 1 and statuses == [] and asked == [(head, {before: "SUCCESS"})], (s, posted, statuses, asked)
gate.gh = final_gh(["ready-to-merge"], posted)
assert gate.exit_code(gate.state(1, None, final=True)) == 2 and len(posted) == 1, "labeled once, then waited for"
gate.gh = final_gh(["ready-to-merge"], posted, [host_ok])
assert gate.exit_code(gate.state(1, None, final=True)) == 7, "the slow jobs are in, the walk is not"
gate.gh = final_gh([], posted, [host_ok])
assert gate.exit_code(gate.state(1, None, final=True)) == 7 and len(posted) == 1, "no slow job to start"
posted.clear()
gate.gh = final_gh([], posted, commits=[walked(before, "SUCCESS"), walked(head, others=True)])
assert gate.exit_code(gate.state(1, before, final=True)) == 4 and statuses == [], "a head nobody named gets no status"
assert gate.exit_code(gate.state(1, head)) == 6 and posted == []
assert len(statuses) == 1 and f"repos/leepokai/Codync/statuses/{head}" in statuses[0], statuses
assert {"state=pending", "context=walk on a Mac", "description=Waits for a Mac: apps/ios/App/CodyncApp.swift"} < set(statuses[0]), statuses
gate.gh = final_gh([], posted, commits=[walked(head, "PENDING")])
assert gate.exit_code(gate.state(1, head, final=True)) == 7 and len(statuses) == 1, "said once"
posted.clear()
# Walked, it merges like any other change.
gate.mac_walk.waiting = lambda sha, walks: []
assert gate.exit_code(gate.state(1, head, final=True)) == 2 and len(posted) == 1 and len(statuses) == 1
posted.clear()
gate.mac_walk.waiting, gate.mac_walk.run = real_waiting, gate.bounded
gate.gh = fake_gh

# A final run that fails only in its slow jobs reruns each such run's failed jobs once, by itself: a pass is flaky and
# merges; a second failure, or any failure outside the final run, is real (docs/guides/pr-loops.md).
final_ok = {**pending_final, "state": "SUCCESS"}
e2e_url = "https://github.com/leepokai/Codync/actions/runs/40/job/41"
e2e_failed = {**failed, "workflowName": "Android e2e", "name": "Android emulator · 1 of 6", "detailsUrl": e2e_url}
lint_failed = {**failed, "workflowName": "codync-host", "name": "lint", "detailsUrl": "https://github.com/leepokai/Codync/actions/runs/50/job/51"}
first = [{"id": 40, "name": "Android e2e", "run_attempt": 1, "status": "completed"}]
reran = []
gate.gh = lambda *args: reran.append(args)
roll = [final_ok, e2e_failed]
assert gate.ran_final(roll) == {"Android e2e"}
# A final run whose status says it ran but whose slow jobs were all skipped (a broken `run` output) passes nothing.
linked = {**final_ok, "targetUrl": "https://github.com/leepokai/Codync/actions/runs/40"}
e2e_ok = {**ok, "workflowName": "Android e2e", "name": "Android emulator · 1 of 6", "detailsUrl": e2e_url}
decide_ok = {**e2e_ok, "name": "final / decide"}
assert gate.skipped_final([linked, decide_ok]) == ["final run: Android e2e (no slow job ran)"]
assert gate.skipped_final([linked, decide_ok, e2e_ok]) == []
# Only a job of the final run itself counts: the push run's success in the same workflow (host's lint) doesn't, nor
# does a status that links no run.
push_ok = {**e2e_ok, "name": "lint", "detailsUrl": "https://github.com/leepokai/Codync/actions/runs/39/job/1"}
assert gate.skipped_final([linked, decide_ok, push_ok]) == ["final run: Android e2e (no slow job ran)"]
assert gate.skipped_final([final_ok, e2e_ok]) == ["final run: Android e2e (no slow job ran)"]
assert gate.rerun_final(roll, ["Android emulator · 1 of 6"], first, {"Android e2e"}) == [40]
assert reran == [("api", "-X", "POST", "repos/leepokai/Codync/actions/runs/40/rerun-failed-jobs")], reran
reran.clear()
again = [{**first[0], "run_attempt": 2}]
assert gate.rerun_final(roll, ["Android emulator · 1 of 6"], again, {"Android e2e"}) == [] and reran == []
assert gate.rerun_final([*roll, lint_failed], ["Android emulator · 1 of 6", "lint"], first, {"Android e2e"}) == []
assert gate.rerun_final(roll, ["Android emulator · 1 of 6"], first, set()) == []
# While its rerun goes, the gate waits; the attempt it replaced is flaky, not an earlier failure to settle.
assert decided(ci="fail", reran=[40]) == (False, False, 2)
gate.gh = fake_gh
assert gate.earlier_failures([{"id": 6, "name": "Android e2e", "run_attempt": 2}], {"Android e2e"}) == []
assert len(gate.earlier_failures([{"id": 6, "name": "Android e2e", "run_attempt": 2}], {"Android e2e"}, flaky=True)) == 2
# What a push would cut short: a check or reviewer still at work, never GitHub computing mergeability.
assert gate.busy({**base, "ci": "pending"}) and gate.busy({**base, "greptile": {"current": False}})
assert gate.busy({**base, "deferred": ["x"], "labeled": True})
assert not gate.busy({**base, "mergeable": "UNKNOWN"}) and not gate.busy({**base, "ci": "fail"})
# A red head the gate settled without Greptile, silent past REVIEW_WAIT (exit 1 above: fix it), takes its fix's push.
silent = {**base, "greptile": missing_review, "waited_out": True}
assert not gate.busy({**silent, "ci": "fail"}) and gate.busy(silent) and gate.busy({**silent, "ci": "fail", "running": [3]})
# Greptile out of credits is waited for no longer, by a push either.
assert not gate.busy({**base, "greptile": {"current": False, "out_of_credits": {"at": "x"}}})

# Greptile out of credits. Its notice is on one pull request of the repository, so the repository's comments are read,
# last updated first.
NOW = datetime.datetime(2026, 12, 20, 15, tzinfo=datetime.timezone.utc)
NOTICE = ("Your organization's open-source credits are used up. Approved open-source repositories resume when the next "
          "monthly credits arrive, or a billing admin can [let them use standard credits](https://app.greptile.com/x) to "
          "resume now.\n\n<!-- greptile-credit-pause:6f01c142-a391-44e9-b77b-4c5e3eccb9c7 -->")


def said(body, at, login="greptile-apps[bot]", kind="Bot", edited=None, association="NONE"):
    return {"user": {"login": login, "type": kind}, "body": body, "created_at": f"2026-12-{at}Z",
            "updated_at": f"2026-12-{edited or at}Z", "author_association": association, "html_url": f"https://x/{at}"}


def paused(*comments, pages=None):
    """credit_pause() over the repository's comments, and how many pages it read."""
    listed = sorted(comments, key=lambda c: c["updated_at"], reverse=True)
    read = []

    def pages_of(*args):
        assert "sort=updated&direction=desc&since=2026-11-19T15:00:00Z" in args[1], args
        page = int(args[1].rsplit("=", 1)[1])
        read.append(page)
        return listed[(page - 1) * 100:page * 100]

    gate.gh = pages_of
    found = gate.credit_pause(NOW)
    return found and found["created_at"], len(read)


notice = said(NOTICE, "20T12:18:22")
scored = summary(4, old)["body"]
assert paused(notice) == ("2026-12-20T12:18:22Z", 1)
assert paused() == (None, 1)
# Reviews before it, and a reply or anyone's comment after it, change nothing; a review after it, also as an edit of an
# old pull request's summary or outside-diff comment, means the credits are back.
assert paused(said(scored, "20T12:15:43"), notice, said("That makes sense.", "20T13:31:38"), said(scored, "20T14:00:00", "someone", "User"))[0]
assert paused(notice, said(scored, "20T12:30:00"))[0] is None
assert paused(notice, said(scored, "01T10:00:00", edited="20T12:30:00"))[0] is None
assert paused(notice, said(f"{gate.OUTSIDE}\nx", "01T10:00:00", edited="20T12:30:00"))[0] is None
# A notice edited after that review is still the older of the two, and a newer notice after the review counts again.
assert paused(said(NOTICE, "20T12:18:22", edited="20T14:00:00"), said(scored, "20T12:30:00"))[0] is None
assert paused(notice, said(scored, "20T12:30:00"), said(NOTICE, "20T14:00:00"))[0] == "2026-12-20T14:00:00Z"
# Only Greptile's own app says it, as the whole comment: not someone's copy, a summary quoting it, or last month's.
assert paused(said(NOTICE, "20T12:18:22", "leepokai", "User"))[0] is None
assert paused(said(NOTICE, "20T12:18:22", "greptile-apps[bot]", "User"))[0] is None
assert paused(said("This PR matches:\n" + NOTICE, "20T12:18:22"))[0] is None
assert paused(said(NOTICE + "\nis what it looks for", "20T12:18:22"))[0] is None
assert paused({**notice, "created_at": "2026-11-01T00:00:00Z"})[0] is None
# Buried under a busy month it is still found; while Greptile works one page is enough.
chatter = [said("hi", f"20T13:{i // 60:02}:{i % 60:02}", ME, "User") for i in range(250)]
assert paused(notice, *chatter) == ("2026-12-20T12:18:22Z", 3)
assert paused(notice, *chatter, said(scored, "20T14:30:00")) == (None, 1)

# No notice: our ask for this head, unanswered for ASK_WAIT.
HEAD_AT = "2026-12-20T13:50:00Z"
ask = said("@greptileai review", "20T14:00:00", ME, "User", association="OWNER")


def asked(*comments, since=HEAD_AT, at="15:00", threads=(), permission="admin", checks=()):
    def answer(*args):
        return {"permission": permission} if "/collaborators/" in args[1] else []

    gate.gh = answer
    h, m = map(int, at.split(":"))
    found = gate.out_of_credits(list(comments), threads, since, NOW.replace(hour=h, minute=m), checks)
    return found and (found["reason"], found["url"])


NO_ANSWER = ("no_answer", "https://x/20T14:00:00")
assert asked(ask) == NO_ANSWER
assert asked(ask, at="14:30") == NO_ANSWER
# Never asked, still within the wait, asked for an earlier head or with no run to date the head by.
assert asked() is None
assert asked(ask, at="14:29") is None
assert asked(ask, since="2026-12-20T14:10:00Z") is None
assert asked(ask, since=None) is None
# Asking again doesn't start the wait over.
assert asked(ask, said("@greptileai review", "20T14:50:00", ME, "User", association="OWNER")) == NO_ANSWER
# Any answer on the pull request after the ask: a comment, an edited summary (a low score too), a reply in a thread. One
# from before it is none.
assert asked(ask, said("On it.", "20T14:05:00")) is None
assert asked(said(scored, "20T11:00:00", edited="20T14:05:00"), ask) is None
assert asked(said(scored, "20T11:00:00"), ask) == NO_ANSWER
replied = thread("x", ("greptile-apps", "makes sense"))
for at, want in (("2026-12-20T14:05:00Z", None), ("2026-12-20T13:55:00Z", NO_ANSWER)):
    for c in replied["comments"]["nodes"]:
        c["createdAt"] = at
    assert asked(ask, threads=[replied]) == want, at
assert asked(ask, checks=["2026-12-20T14:01:00Z"]) is None
assert asked(ask, checks=["2026-12-20T13:51:00Z"]) == NO_ANSWER
# Only an ask of someone who can write counts, and only an ask.
outsider = said("@greptileai review", "20T14:00:00", "someone", "User", association="CONTRIBUTOR")
assert asked(outsider) is None
assert asked({**outsider, "author_association": "COLLABORATOR"}, permission="read") is None
assert asked({**outsider, "author_association": "COLLABORATOR"}, permission="write") == NO_ANSWER
assert asked({**ask, "body": "I'll comment `@greptileai review` later"}) is None

# The head's time is its first pull_request run on this branch, or a later force push back to it.
def started(at, event="pull_request", branch="fix/x"):
    return {"created_at": at, "event": event, "head_branch": branch}


dated = [started("2026-12-20T10:00:00Z", branch="other"), started("2026-12-20T11:00:00Z", "push"),
         started("2026-12-20T14:00:00Z"), started("2026-12-20T13:00:00Z")]
assert gate.head_since(dated, "fix/x", []) == "2026-12-20T13:00:00Z"
assert gate.head_since(dated, "fix/x", ["2026-12-20T12:00:00Z"]) == "2026-12-20T13:00:00Z"
assert gate.head_since(dated, "fix/x", ["2026-12-20T14:30:00Z"]) == "2026-12-20T14:30:00Z"
assert gate.head_since(dated[:2], "fix/x", ["2026-12-20T14:30:00Z"]) is None


def gated(base="dev", paths=("tools/x.py",), comments=(), repository=(notice,), status="COMPLETED", checks=(), workflows=("CI",), rebased=(), runs=None):
    """state() of a green pull request against a fake GitHub; `repository` is every comment in it, or an error, `runs`
    the head's workflow runs (started()) instead of one of each of `workflows`."""
    def answer(*args):
        path = next((a for a in args if a == "graphql" or a.startswith("repos/")), "")
        if args[:2] == ("pr", "view"):
            return {"headRefOid": head, "headRefName": "feat/x", "baseRefName": base, "title": "feat(host): x", "mergeable": "MERGEABLE",
                    "statusCheckRollup": [{**ok, "status": status}, *checks]}
        if "/collaborators/" in path:
            return {"permission": "admin"}
        if "/actions/runs?" in path:
            return [{"id": i, "name": name, "status": "completed", "conclusion": "success", "run_attempt": 1, **run}
                    for i, (name, run) in enumerate([("CI", r) for r in runs] if runs else
                                                    [(w, started(HEAD_AT, branch="feat/x")) for w in workflows], 1)]
        if "/issues/comments?" in path:
            assert status == "COMPLETED", "read the repository while checks still run"
            if isinstance(repository, Exception):
                raise repository
            return list(repository)
        if path == "graphql":
            return [{"data": {"repository": {"pullRequest": {"timelineItems": {"nodes": []}, "rebased": {"nodes": [{"createdAt": at} for at in rebased]}, "commits": {"nodes": []},
                                                          "reviewThreads": {"nodes": []}}}}}]
        if "/files?" in path:
            return [[{"filename": p} for p in paths]]
        if "/issues/5/comments" in path:
            return [[{**said("", "20T13:55:00", gate.CODEX), **codex("completed")}, *comments]]
        raise AssertionError(args)

    gate.gh = answer
    return gate.state(5, None)


s = gated()
assert s["ready"] and s["greptile"]["out_of_credits"] == {
    "reason": "credits_used_up", "url": notice["html_url"], "since": notice["created_at"]}, s
assert s["greptile"]["note"].startswith("Merging aaaaaaa without a Greptile score: its credits are used up") and notice["html_url"] in s["greptile"]["note"]
# A part of a chain opens into the part before it: green there, it still merges nowhere, and the final run never starts
# (Claude, Greptile and Prove run only into dev). Its next push is never refused: no reviewer is at work on it.
s = gated("feat/part-1")
assert not s["ready"] and s["settled"] and gate.exit_code(s) == 1 and "gh pr edit <n> --base dev" in s["base_problem"], s
assert gate.holding(s) == "base" and not gate.busy({**s, "ci": "pending"})
assert decided(base_problem="x", deferred=["Android e2e"]) == (False, True, 1)
# Pointed at dev after its checks ran against the other base, it needs a push; checks that ran since then count.
s = gated(rebased=["2026-12-20T23:00:00Z"])
assert not s["ready"] and "merge origin/dev in and push" in s["base_problem"], s
assert gated(rebased=["2026-12-20T01:00:00Z"])["ready"]
# The wait for a silent reviewer starts with the pull request, not with a run dispatched on its commit before it opened
# (tools/cloud-tests.mjs beside the walk): Codex, still reading, is waited for.
def minutes_ago(minutes, event="pull_request"):
    at = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(minutes=minutes)
    return started(at.strftime("%Y-%m-%dT%H:%M:%SZ"), event, "feat/x")


reading = {**said("", "20T14:00:00", gate.CODEX), **codex("running")}
s = gated(comments=[reading], runs=[minutes_ago(45, "workflow_dispatch"), minutes_ago(5)])
assert not s["waited_out"] and not s["ready"] and not s["settled"] and gate.busy(s), s
s = gated(comments=[reading], runs=[minutes_ago(50, "workflow_dispatch"), minutes_ago(45)])
assert s["waited_out"] and s["ready"], s
changed_screens = [comment("<!-- ui-screenshots desktop:0123456789ab -->", CI_USER)]
s = gated(comments=changed_screens, workflows=("CI", "UI screenshots"))
assert s["ready"] and s["pictures"] == ["desktop"]
# Every change a picture can show taken back: CI draws nothing on this head, so nobody could explain the older list.
assert gated(comments=changed_screens)["pictures"] == []
# A release gathers changes whose own pull requests said why.
assert gated("main", comments=changed_screens, workflows=("CI", "UI screenshots"))["pictures"] == []
# A sensitive path may merge too, and `sensitive` still names it (after-code-change's local reviewer reads it then).
s = gated(paths=("tools/pr-gate.py",))
assert s["ready"] and s["sensitive"] == ["tools/pr-gate.py"] and s["min_score"] == 5
asked_for = said("@greptileai review", "20T14:00:00", ME, "User", association="OWNER")
assert gated(paths=("tools/pr-gate.py",), repository=(), comments=[asked_for])["greptile"]["out_of_credits"]["reason"] == "no_answer"
# Greptile back, its 5/5 is needed again.
assert not gated(paths=("tools/pr-gate.py",), repository=())["ready"]
assert not gated(paths=("tools/pr-gate.py",), comments=[said(summary(4, head)["body"], "20T13:55:00")])["ready"]
# A release into main may too, but only once its own checks passed; with Greptile back it needs the score again.
release = [{**c, "detailsUrl": ""} for c in (kit, *shards, reconnect, agents, cursor)]
assert gated(base="main", checks=release)["ready"] and gated(base="main", checks=release, repository=(), comments=[asked_for])["ready"]
assert not gated(base="main")["ready"] and not gated(base="main")["settled"]
assert not gated(base="main", checks=release, repository=())["ready"]
# Back since the notice and reviewing this very head: its check is there before the first score anywhere. One that
# started before the notice, and never scored, is no sign of that.
review_check = {**greptile_check, "startedAt": "2026-12-20T13:50:06Z"}
for check in (review_check, {**review_check, "status": "COMPLETED", "conclusion": "SUCCESS"}):
    s = gated(checks=[check])
    assert (s["ready"], s["settled"], s["greptile"]["out_of_credits"]) == (False, False, None), s
assert gated(checks=[{**review_check, "startedAt": "2026-12-20T12:10:00Z"}])["ready"]
# The old rule while Greptile works, once it scored this head, and while checks still run.
assert not gated(repository=())["ready"] and not gated(repository=())["settled"]
low = said(summary(3, head)["body"], "20T13:55:00")
assert not gated(comments=[low])["ready"] and gated(comments=[low])["greptile"]["out_of_credits"] is None
assert gated(status="IN_PROGRESS")["greptile"]["out_of_credits"] is None
# A GitHub call that fails is an error (exit 3, tried again), never "out of credits".
try:
    gated(repository=gate.subprocess.CalledProcessError(1, ["gh"], stderr="HTTP 502"))
    raise AssertionError("a failed read passed")
except gate.subprocess.CalledProcessError:
    pass


# --watch: one line, printed once the gate settles; GitHub errors and unsettled states stay silent until the budget ends.
import contextlib
import io
import os
import tempfile

real_gh_text = gate.gh_text
full = {**base, "pr": 934, "head": "e751abc" + "0" * 33, "ci": "fail", "failing": ["host / test", "lint"],
        "failing_jobs": [{"check": "host / test", "job": 7, "url": "https://github.com/x/actions/runs/1/job/7"}],
        "greptile": {**base["greptile"], "score": 5}, "unhandled": [{"why": "no reply"}] * 2}
gate.judge(full)


class Events:
    """A Listener stand-in: no process, no waiting; counts the waits watch() asks for."""
    alive = True
    heard = False

    def __init__(self):
        self.waits = []

    def wait(self, seconds):
        self.waits.append(seconds)


def watched(states, events=None, budget=3600, hold=0):
    """watch() over `states` (a dict, or an exception to raise), in a scratch folder: (exit code, output with the
    folder written <dir>, events, the logs read, the files written)."""
    events = events or Events()
    feed = iter(states)

    def next_state(*_):
        s = next(feed)
        if isinstance(s, Exception):
            raise s
        return {**s}

    logs = []
    gate.state, gate.gh_text = next_state, lambda *a, **k: logs.append(a) or "\n".join(f"line {i}" for i in range(500))
    out = io.StringIO()
    with tempfile.TemporaryDirectory() as scratch:
        gate.DETAILS = pathlib.Path(scratch) / "gate"
        code = gate.watch(934, None, False, budget, events, "python3 tools/pr-gate.py 934 --watch", out, hold)
        saved = {p.name: p.read_bytes() for p in gate.DETAILS.iterdir()}
    return code, out.getvalue().replace(str(gate.DETAILS), "<dir>"), events, logs, saved


waiting = {**full, "ci": "pending", "failing": [], "running": [1], "greptile": {**full["greptile"], "current": False}}
gate.judge(waiting)
failed = gate.subprocess.CalledProcessError(1, ["gh"], stderr="HTTP 502")
code, out, events, logs, saved = watched([waiting, failed, waiting, full])
assert code == 1 and out.count("\n") == 1, out
# Paths are absolute: a step's shell may be anywhere by the time it reads them.
assert out == ('GATE not_ready pr=934 head=e751abc ci=fail score=5/4 unhandled=2 why=ci,unhandled '
               'failing="host / test -> <dir>/gate-934-job7.log; lint -> no log" details=<dir>/gate-934.json\n'), out
# Unsettled: the 5-minute re-check; after a failed call, the 30 s retry.
assert events.waits == [gate.RECHECK, gate.POLL, gate.RECHECK], events.waits
# The log tail is capped (60 lines, 4 KB) and only the failing job's log is read, once.
assert logs == [("run", "view", "--repo", gate.REPO, "--job", "7", "--log-failed")]
tail = saved["gate-934-job7.log"]
assert len(tail) <= gate.TAIL_BYTES + 1 and tail.count(b"\n") <= gate.TAIL_LINES and tail.endswith(b"line 499\n")
assert gate.json.loads(saved["gate-934.json"])["unhandled"] == full["unhandled"]
assert gate.LOG_PREFIX.sub("", "host / test\tRun tests\t2026-12-13T07:31:52.7812474Z error[E0308]: x\nplain") == "error[E0308]: x\nplain"
cleanup = "\n".join(["build"] * 100 + ["boom", "##[error]exit 1"] + ["cleanup"] * 100)
assert gate.tail(cleanup).splitlines()[-6:] == ["##[error]exit 1"] + ["cleanup"] * 5 and "boom" in gate.tail(cleanup)
assert len(gate.tail("x" * 10000)) == gate.TAIL_BYTES
assert gate.tail("a\n" + "b" * 5000 + "\nlast" ) == "last"
# The budget ends while unsettled: exit 2 with what it waits for and the exact command to run again.
code, out, *_ = watched([waiting], budget=0)
assert code == 2 and out == ('GATE waiting pr=934 head=e751abc ci=pending score=-/4 unhandled=2 waiting=ci,greptile '
                             'details=<dir>/gate-934.json rerun="python3 tools/pr-gate.py 934 --watch"\n'), out
# A check this pull request needs and hasn't passed is named.
code, out, *_ = watched([{**waiting, "missing": ["iOS lint / swiftlint"]}], budget=0)
assert code == 2 and ' waiting=ci,missing,greptile missing="iOS lint / swiftlint" details=' in out, out
s = {**base, "pr": 934, "head": head, "failing": [], "failing_jobs": [], "missing": ["iOS lint / swiftlint"]}
gate.judge(s)
code, out, *_ = watched([s], budget=0)
assert code == 2 and ' missing="iOS lint / swiftlint (no run of it is coming: merge origin/dev in and push)" details=' in out, out
code, out, *_ = watched([failed], budget=0)
assert code == 3 and out.startswith('GATE error pr=934 error="HTTP 502" ') and "rerun=" in out, out
# A moved head and fork runs awaiting approval end the watch at once.
code, out, events, *_ = watched([{**full, "head_moved": True, "settled": True}])
assert code == 4 and out.startswith("GATE head_moved ") and events.waits == []
code, out, *_ = watched([{**waiting, "awaiting_approval": [9]}])
assert code == 5 and out.startswith("GATE awaiting_approval "), out
# A settled gate that is green on its face says why it isn't ready.
code, out, *_ = watched([{**base, "pr": 934, "head": head, "failing": [], "failing_jobs": [], "mergeable": "CONFLICTING",
                          "ready": False, "settled": True}])
assert code == 1 and " why=conflict " in out, out
# Without a score, the line says why it passes; what still holds it is never the score.
for change, code_want, want in (({}, 0, "GATE ready pr=934 head=aaaaaaa ci=pass score=-/4 unhandled=0 greptile=skipped:credits_used_up details="),
                                ({"unhandled": [{"why": "no reply"}]}, 1, "GATE not_ready pr=934 head=aaaaaaa ci=pass score=-/4 unhandled=1 greptile=skipped:credits_used_up why=unhandled ")):
    s = {**base, "pr": 934, "head": head, "failing": [], "failing_jobs": [], "greptile": unscored, **change}
    gate.judge(s)
    code, out, *_ = watched([s])
    assert code == code_want and out.startswith(want), out
# Changed screens nobody has explained are named in the line, and the gate passes all the same.
s = {**base, "pr": 934, "head": head, "failing": [], "failing_jobs": [], "pictures": ["android", "desktop"]}
gate.judge(s)
code, out, *_ = watched([s])
assert code == 0 and " pictures=unexplained:android,desktop details=" in out, out
# What waits for a Mac's walk names the files and the command that says what to do.
s = {**base, "pr": 934, "head": head, "failing": [], "failing_jobs": [], "mac": swift * 5, "final": True}
gate.judge(s)
code, out, *_ = watched([s])
assert code == 7 and out == ('GATE needs_mac pr=934 head=aaaaaaa ci=pass score=4/4 unhandled=0 mac="' + ", ".join(swift * 3) + ' and 2 more" '
                             'details=<dir>/gate-934.json walk="python3 tools/mac-walk.py 934"\n'), out
# --hold: a settled verdict waits once for an event (a reviewer's answer), then is checked again; the hold also caps an
# unsettled wait.
clock = [0.0]


class Timed(Events):
    """Events whose waits pass on a clock of their own."""

    def wait(self, seconds):
        super().wait(seconds)
        clock[0] += seconds


def timed(states, events=None, **kw):
    """watched() on a clock that only the waits move."""
    real_time, gate.time = gate.time, type("Clock", (), {"monotonic": staticmethod(lambda: clock[0])})
    try:
        return watched(states, events=events or Timed(), **kw)
    finally:
        gate.time = real_time


code, out, events, *_ = timed([full, full], hold=180)
assert code == 1 and events.waits == [180], events.waits


class Dropped(Timed):
    """The event stream drops 10 s in, with no event: the wait returns early, and later ones sleep through."""

    def wait(self, seconds):
        if not self.waits:
            seconds = 10
            self.alive = False
        super().wait(seconds)


code, _, events, *_ = timed([full, full], events=Dropped(), hold=180)
assert code == 1 and events.waits == [10, 170], events.waits
heard = Events()
heard.heard = True
assert watched([full], events=heard, hold=180)[0] == 1 and heard.waits == []
code, _, events, *_ = timed([waiting, waiting, waiting], hold=180)
assert code == 2 and events.waits == [180], events.waits
# Only a failed job's log is read: a passing job of the same name in another workflow has none to give.
red = {"__typename": "CheckRun", "name": "test", "workflowName": "Host", "conclusion": "FAILURE", "status": "COMPLETED",
       "detailsUrl": "https://github.com/x/actions/runs/1/job/11"}
green = {**red, "workflowName": "Kit", "conclusion": "SUCCESS", "detailsUrl": "https://github.com/x/actions/runs/2/job/22"}
assert [j["job"] for j in gate.failing_jobs([green, red], ["test"])] == [11]
# A wrong command line exits 64, never 2 ("still waiting").
usage = gate.subprocess.run([sys.executable, str(pathlib.Path(__file__).with_name("pr-gate.py")), "1", "--wait", "540"],
                            capture_output=True, text=True)
assert usage.returncode == 64, usage
# A gh call that hangs is a failed call (retried), never a stall.
gate.GH_TIMEOUT, gate.STOP = 5, None
saved_run, gate.subprocess.run = gate.subprocess.run, lambda *a, **k: (_ for _ in ()).throw(gate.subprocess.TimeoutExpired("gh", 0.01))
try:
    real_gh_text("api", "x")
    raise AssertionError("no error")
except gate.subprocess.CalledProcessError as e:
    assert e.returncode == 124 and "timed out" in e.stderr
finally:
    gate.subprocess.run = saved_run
# The details folder is the user's own: a symlink planted there (an outside branch's) is refused, never written through.
with tempfile.TemporaryDirectory() as scratch:
    target = pathlib.Path(scratch) / "elsewhere"
    target.mkdir()
    gate.DETAILS = pathlib.Path(scratch) / "gate"
    gate.DETAILS.symlink_to(target)
    try:
        gate.details_dir()
        raise AssertionError("wrote through a symlink")
    except SystemExit as e:
        assert "not a folder of this user's" in str(e)
    gate.DETAILS.unlink()
    assert gate.details_dir().is_dir() and oct(gate.DETAILS.stat().st_mode & 0o777) == "0o700"
    # The log downloads share what's left of the time: with none left they say where to read the log, and the verdict
    # is still written.
    calls = []
    saved_run = gate.subprocess.run
    gate.gh_text, gate.subprocess.run = real_gh_text, lambda *a, **k: calls.append(k["timeout"]) or type("R", (), {"stdout": "x"})()
    try:
        gate.STOP = gate.time.monotonic() + 30
        gate.save_logs("t", [{"check": "a", "job": 1, "url": "u1"}, {"check": "b", "job": 2, "url": "u2"}])
        assert len(calls) == 2 and all(0 < c <= 30 for c in calls), calls
        gate.STOP = gate.time.monotonic()
        gate.save_logs("t", [{"check": "a", "job": 1, "url": "u1"}])
        assert "no time left" in (gate.DETAILS / "t-job1.log").read_text() and len(calls) == 2
    finally:
        gate.subprocess.run, gate.STOP = saved_run, None
# A last check that hangs until STOP still leaves time to print the verdict inside the shell call's 5 minutes.
assert gate.BUDGET + gate.LOG_ROOM <= 300 - 15, (gate.BUDGET, gate.LOG_ROOM)
# Quotes in a check name can't close the field.
assert gate.quoted('a "b"\nc') == "\"a 'b' c\""

# The event listener: an event cuts the wait short; a listener that can't run (the preview off) turns to polling.
gate.SETTLE = 0
heard = gate.Listener([sys.executable, "-c", "print('event', flush=True); import time; time.sleep(30)"])
start = gate.time.monotonic()
heard.wait(20)
assert gate.time.monotonic() - start < 10 and heard.alive
heard.stop()
dead = gate.Listener([sys.executable, "-c", "raise SystemExit(1)"])
dead.hit.wait(10)
assert not dead.alive
assert not gate.Listener(["/nonexistent/gh"]).alive
code, _, events, *_ = watched([waiting, full], events=type("Off", (Events,), {"alive": False})())
assert events.waits == [gate.POLL], events.waits
print("ok")
