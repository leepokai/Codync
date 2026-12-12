#!/usr/bin/env python3
"""Merge gate for a pull request: CI on its head commit, Greptile's confidence score for that same commit, and every
reviewer's thread handled.

python3 tools/pr-gate.py <pr> [--wait SECONDS] [--approve-ci SHA]

Prints one JSON object. Exit 0: ready (mergeable, CI passed, Greptile scored the head commit `min_score` or higher,
no `unhandled` reviewer thread). Exit 1: settled but not ready (a check failed, a conflict with the base, the score
is lower, or a thread is unhandled). Exit 2: not settled (checks or workflow runs not finished, fork runs awaiting
approval or just approved, Greptile hasn't reviewed the head commit yet, or a Codex review is still running). Exit 3: a GitHub call failed;
rerun. Exit 4: the head is not --approve-ci's SHA.
`min_score` is 4/5, and 5/5 for a pull request into dev that touches a SENSITIVE path (`sensitive` lists them).
The reviewers are Greptile, Codex and the Claude review workflow (a check like any other, so CI waits for it). A thread
of theirs is handled once it is resolved and either its reviewer resolved it itself (it saw the fix) or someone replied
in it (what fixed it, or why it isn't fixed): `unhandled` lists the others with the reason. Codex reviews a pull request
once, when it opens: the gate waits while its summary comment says that review isn't finished.
--wait polls every 30 s until settled or SECONDS pass. --approve-ci SHA pins the gate to SHA, a commit whose whole
diff has had its security check (docs/guides/security-check.md), and approves fork CI runs awaiting approval while
the PR's head is SHA.
A pull request into main (a release) also needs the iPhone's macOS checks, which pull requests into dev never run
(RELEASE_CHECKS): until each has passed on the head commit, the gate isn't settled.
"""

import argparse
import fnmatch
import json
import re
import subprocess
import sys
import time

REPO = "leepokai/Codync"
GREPTILE = "greptile-apps[bot]"
CODEX = "chatgpt-codex-connector[bot]"
# Whose review threads hold the merge; github-actions is the Claude review workflow (tools/claude-review.py).
REVIEWERS = ("greptile-apps", "chatgpt-codex-connector", "github-actions")
MIN_SCORE = 4
SENSITIVE_SCORE = 5
# Paths whose pull requests into dev need Greptile's 5/5 (docs/guides/clean-code.md#into-dev-through-a-pull-request):
# CI and permission config, the gate and security tooling, auth and logins, crypto, E2E and push encryption, secrets,
# the cloud and the relays. fnmatch globs: `*` also crosses `/`. A release into main keeps 4/5: each of its changes
# already passed this on dev, and a release diff touches some of these almost every time.
SENSITIVE = (
    # CI, hooks, review and permission config.
    ".github/workflows/*", "*/.github/workflows/*", ".githooks/*", ".greptile/*", ".claude/settings.json",
    "tools/hooks/*", "osv-scanner.toml", "*.entitlements", "apps/desktop/resources/entitlements*",
    # The merge gate and security tooling.
    "tools/pr-gate*", "tools/release-gate*", "tools/release-deploy*", "tools/pr-validation*", "tools/pr-security-scan*",
    "tools/untrusted-vm*", "tools/review-issue-pr/*", "docs/guides/security-check.md", "docs/guides/issue-pr-review.md",
    "SECURITY.md",
    # Secrets.
    ".env.*", "docs/reference/secrets.md", "host/src/market/vault*", "*credential*", "*Credential*",
    # Auth and logins.
    "*/auth.*", "*/auth/*", "*oauth*", "*OAuth*", "*login_profiles*", "*LoginProfile*", "host/src/local_api.rs",
    "apps/desktop/src/main/browser-authentication.ts",
    # Crypto, pairing, E2E and push encryption.
    "host/src/remote/*", "host/src/pair_cli.rs", "*crypto*", "*Crypto*", "*EncryptedChannel*", "*Pairing*",
    "apps/desktop/src/main/channel/*", "apps/ios/NotificationService/*", "apps/ios/App/Push.swift",
    "apps/android/app/src/main/kotlin/com/codync/android/PushService.kt", "*/core/PushRelay.kt",
    # The cloud, the relays and the network between computers.
    "cloud/*", "relay/*", "private-relay/*", "host/crates/network/*",
)
FAILED = {"FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE", "ERROR"}
# (workflow, job) of the iPhone's macOS checks: kit.yml and ios-e2e.yml run only on pull requests into main
# (docs/guides/test-stack.md#phones-in-ci).
RELEASE_CHECKS = (("iOS Kit", "test"), ("iOS e2e", "ios"), ("iOS e2e", "iphone-reconnect"))
THREADS = """query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    reviewThreads(first: 100, after: $endCursor) {
      pageInfo { hasNextPage endCursor }
      nodes { isResolved path line resolvedBy { login } comments(first: 100) { nodes { author { login } url } } }
    } } } }"""
REVIEWED = re.compile(r"\]\(https://github\.com/[^/\s]+/[^/\s]+/commit/([0-9a-f]{40})\)")


def gh(*args):
    out = subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout
    return json.loads(out) if out.strip() else None


def greptile(comments, head):
    """Score and reviewed commit from Greptile's summary comment (it edits one comment per PR on each review).

    The summary, findings and diagram above the footer paraphrase the untrusted PR, so both come from the footer:
    the last score marker, and the last commit link on the last "Last reviewed commit:" line."""
    for c in reversed(comments):
        scores = re.findall(r"greptile_confidence_score:(\d)", c["body"])
        if c["user"]["login"] != GREPTILE or not scores:
            continue
        lines = [line for line in c["body"].splitlines() if "Last reviewed commit:" in line]
        shas = REVIEWED.findall(lines[-1]) if lines else []
        sha = shas[-1] if shas else None
        return {"score": int(scores[-1]), "commit": sha, "current": sha == head}
    return {"score": None, "commit": None, "current": False}


def bot(login):
    """GraphQL names a bot without the "[bot]" suffix REST gives it."""
    return (login or "").removesuffix("[bot]")


def codex_running(comments):
    """Whether Codex says (in the summary comment only it can write) that its code review hasn't finished."""
    for c in reversed(comments):
        state = re.search(r"<!-- codex-review-state:v1 (\{.*?\}) -->", c["body"])
        if c["user"]["login"] == CODEX and state:
            return json.loads(state.group(1))["code_review"]["status"] not in (None, "completed")
    return False


def unhandled(threads):
    """The reviewers' threads not yet handled, each with why: still open, or resolved with nobody's word on it."""
    out = []
    for t in threads:
        comments = t["comments"]["nodes"]
        author = bot((comments[0]["author"] or {}).get("login")) if comments else None
        if author not in REVIEWERS:
            continue
        logins = [bot((c["author"] or {}).get("login")) for c in comments[1:]]
        replied = any(login and login != author for login in logins)
        by_author = bot((t.get("resolvedBy") or {}).get("login")) == author
        why = ("unresolved" if not t["isResolved"]
               else None if replied or by_author else "resolved without a reply saying what fixed it or why not")
        if why:
            out.append({"path": t["path"], "line": t["line"], "url": comments[0]["url"], "why": why})
    return out


def sensitive(paths):
    """The changed paths that make a pull request sensitive (SENSITIVE)."""
    return [p for p in paths if any(fnmatch.fnmatchcase(p, g) for g in SENSITIVE)]


def min_score(base, touched):
    return SENSITIVE_SCORE if base != "main" and touched else MIN_SCORE


def ci(rollup):
    """("pass" | "fail" | "pending", failing check names); Greptile's own check is the score, not CI."""
    failing, pending, seen = [], False, False
    for c in rollup:
        name = c.get("name") or c.get("context") or ""
        if "greptile" in name.lower():
            continue
        seen = True
        if c.get("__typename") == "StatusContext":
            state = c.get("state")
            pending |= state in ("PENDING", "EXPECTED")
            if state in ("FAILURE", "ERROR"):
                failing.append(name)
        elif c.get("status") != "COMPLETED":
            pending = True
        elif c.get("conclusion") in FAILED:
            failing.append(name)
    return ("fail" if failing else "pending" if pending or not seen else "pass"), failing


def missing(rollup, base):
    """The RELEASE_CHECKS a pull request into `base` needs that haven't passed yet ("workflow / job")."""
    if base != "main":
        return []
    passed = {(c.get("workflowName"), c.get("name")) for c in rollup
              if c.get("__typename") == "CheckRun" and c.get("conclusion") == "SUCCESS"}
    return [f"{w} / {j}" for w, j in RELEASE_CHECKS if (w, j) not in passed]


def decide(s):
    """(ready, settled) from a gathered state."""
    if s["head_moved"] or s["mergeable"] == "CONFLICTING":
        return False, True
    # Runs approved by this call haven't started yet, whatever the rollup says.
    if s["approved"]:
        return False, False
    ci_done = (s["ci"] == "pass" and not s["running"] and not s["awaiting_approval"] and not s["missing"]
               and s["mergeable"] == "MERGEABLE")
    reviewed = s["greptile"]["current"] and not s["codex_running"]
    ready = ci_done and reviewed and s["greptile"]["score"] >= s["min_score"] and not s["unhandled"]
    # A red gate settles only once every run and reviewer is in, so one round of fixes takes all of it.
    return ready, reviewed and (ci_done or (s["ci"] == "fail" and not s["running"]))


def exit_code(s):
    if "error" in s:
        return 3
    if s["head_moved"]:
        return 4
    return 0 if s["ready"] else 1 if s["settled"] else 2


def state(pr, expected):
    view = gh("pr", "view", str(pr), "--repo", REPO, "--json", "headRefOid,baseRefName,mergeable,statusCheckRollup")
    head = view["headRefOid"]
    runs = gh("api", f"repos/{REPO}/actions/runs?head_sha={head}&per_page=100",
              "--jq", "[.workflow_runs[] | {id, status, conclusion}]") or []
    # A fork run awaiting approval reads status "completed", conclusion "action_required"; approved, it is queued.
    waiting = [r["id"] for r in runs if r["conclusion"] == "action_required"]
    running = [r["id"] for r in runs if r["status"] != "completed"]
    approved = []
    if waiting and expected == head:
        for run in waiting:
            gh("api", "-X", "POST", f"repos/{REPO}/actions/runs/{run}/approve")
        approved, waiting = waiting, []
    checks, failing = ci(view["statusCheckRollup"])
    pages = gh("api", "--paginate", "--slurp", f"repos/{REPO}/issues/{pr}/comments")
    owner, name = REPO.split("/")
    comments = [c for page in pages for c in page]
    threads = gh("api", "graphql", "--paginate", "--slurp", "-F", f"owner={owner}", "-F", f"name={name}",
                 "-F", f"number={pr}", "-f", f"query={THREADS}") or []
    # A release into main keeps MIN_SCORE whatever it touches (SENSITIVE), so its files aren't read.
    files = [] if view["baseRefName"] == "main" else [
        f for page in gh("api", "--paginate", "--slurp", f"repos/{REPO}/pulls/{pr}/files?per_page=100")
        for f in page]
    # A rename counts by its old path too: moving a sensitive file away is a change to it.
    touched = sensitive([p for f in files for p in (f["filename"], f.get("previous_filename")) if p])
    s = {"pr": pr, "head": head, "head_moved": bool(expected) and head != expected, "mergeable": view["mergeable"],
         "ci": checks, "failing": failing, "missing": missing(view["statusCheckRollup"], view["baseRefName"]),
         "running": running, "awaiting_approval": waiting, "approved": approved,
         "greptile": greptile(comments, head), "codex_running": codex_running(comments),
         "sensitive": touched, "min_score": min_score(view["baseRefName"], touched),
         "unhandled": unhandled([t for page in threads
                                 for t in page["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]])}
    s["ready"], s["settled"] = decide(s)
    return s


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("pr", type=int)
    p.add_argument("--wait", type=int, default=0, metavar="SECONDS")
    p.add_argument("--approve-ci", metavar="SHA")
    a = p.parse_args()
    deadline = time.monotonic() + a.wait
    while True:
        try:
            s = state(a.pr, a.approve_ci)
        except subprocess.CalledProcessError as e:
            # A transient GitHub error is retried while --wait allows, never reported as a gate result.
            s = {"pr": a.pr, "error": (e.stderr or str(e)).strip()}
        # Runs awaiting an approval this call may not give never start: stop instead of waiting them out.
        if s.get("settled") or s.get("awaiting_approval") or time.monotonic() >= deadline:
            break
        time.sleep(30)
    print(json.dumps(s, indent=2))
    sys.exit(exit_code(s))


if __name__ == "__main__":
    main()
