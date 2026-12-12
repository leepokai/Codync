"""Self-check for pr-gate.py: python3 tools/pr-gate-test.py"""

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
assert gate.ci([running, failed]) == ("fail", ["test"])
assert gate.ci([]) == ("pending", [])
assert gate.ci([greptile_check]) == ("pending", [])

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



def thread(*authors, resolved=False, by=None):
    return {"isResolved": resolved, "path": "a.py", "line": 3, "resolvedBy": {"login": by} if by else None,
            "comments": {"nodes": [{"author": {"login": a} if a else None, "url": f"u{i}"} for i, a in enumerate(authors)]}}


# A Greptile thread is handled once resolved, by Greptile itself (it saw the fix) or with someone's reply in it.
assert gate.unhandled([thread("greptile-apps", "leepokai", resolved=True, by="leepokai"),
                       thread("greptile-apps", resolved=True, by="greptile-apps[bot]")]) == []
assert [t["why"] for t in gate.unhandled([thread("greptile-apps"), thread("greptile-apps", "leepokai")])] == \
    ["unresolved", "unresolved"]
assert gate.unhandled([thread("greptile-apps", resolved=True, by="leepokai")])[0]["why"].startswith("resolved without")
# Greptile's own follow-up is no reply, nor is a deleted account's; other reviewers' threads aren't the gate's.
assert len(gate.unhandled([thread("greptile-apps", "greptile-apps", None, resolved=True, by="leepokai")])) == 1
assert gate.unhandled([thread("chatgpt-codex-connector"), thread()]) == []
assert gate.unhandled([thread("greptile-apps")])[0] == {"path": "a.py", "line": 3, "url": "u0", "why": "unresolved"}

# Sensitive paths need 5/5 into dev; a release into main keeps 4/5.
for path in (".github/workflows/host.yml", "host/crates/agent/.github/workflows/ci.yml", "cloud/src/index.ts",
             "relay/src/fcm.ts", "host/src/remote/crypto.rs", "apps/desktop/src/main/channel/crypto.ts",
             "apps/ios/Kit/Sources/CodyncKit/Client/RelayCrypto.swift", "host/src/agent/auth/proxied.rs",
             "host/crates/agent/src/acp/auth.rs", "host/src/market/oauth/device.rs", "host/src/market/vault.rs",
             "tools/pr-gate.py", "tools/untrusted-vm.py", "tools/pr-security-scan.py", "docs/guides/security-check.md",
             ".env.production.example", "apps/ios/NotificationService/NotificationService.swift", ".greptile/config.json",
             "apps/android/core/src/main/kotlin/com/codync/android/core/EncryptedChannel.kt"):
    assert gate.sensitive([path]) == [path], path
assert gate.sensitive(["host/src/hub.rs", "apps/desktop/src/renderer/views/Chat.tsx", "docs/guides/development.md",
                       "AGENTS.md", ".github/pull_request_template.md"]) == []
assert gate.min_score("dev", ["cloud/x"]) == 5
assert gate.min_score("dev", []) == 4
assert gate.min_score("main", ["cloud/x"]) == 4

base = {"head_moved": False, "mergeable": "MERGEABLE", "ci": "pass", "running": [], "awaiting_approval": [], "missing": [],
        "approved": [], "proven": False, "require_proven": False, "greptile": {"score": 4, "commit": head, "current": True}, "min_score": 4, "unhandled": [], "title_problems": []}


def decided(**change):
    s = {**base, **change}
    s["ready"], s["settled"] = gate.decide(s)
    return s["ready"], s["settled"], gate.exit_code(s)


assert decided() == (True, True, 0)
assert decided(missing=["iOS e2e / iPhone simulator · 1 of 3"]) == (False, False, 2)
assert decided(greptile={"score": 3, "commit": head, "current": True}) == (False, True, 1)
assert decided(min_score=5) == (False, True, 1)
assert decided(min_score=5, greptile={"score": 5, "commit": head, "current": True}) == (True, True, 0)
# An unhandled Greptile thread holds a passing score.
assert decided(unhandled=[{"why": "unresolved"}]) == (False, True, 1)
assert decided(greptile={"score": 5, "commit": old, "current": False}) == (False, False, 2)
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
print("ok")
