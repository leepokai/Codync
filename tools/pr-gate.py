#!/usr/bin/env python3
"""Merge gate for a pull request: CI on its head commit, Greptile's confidence score for that same commit, and every
reviewer's finding answered.

python3 tools/pr-gate.py <pr> [--watch [--budget SECONDS]] [--approve-ci SHA] [--require-proven] [--require-score] [--final]
python3 tools/pr-gate.py --run <run id> --watch [--budget SECONDS]

Prints one JSON object (with --watch, one GATE line: watch() below). Exit 0: ready (mergeable, CI passed, Greptile scored the head commit `min_score` or higher,
nothing `unhandled`, no `title_problems`). Exit 1: settled but not ready (a check failed, a conflict with the
base, a title into dev that isn't a Conventional Commit subject (tools/commit-msg.mjs), the score is lower, a finding
is unhandled, or `base_problem`: the pull request is a part of a chain that still opens into the part before it, or its
checks started before its base changed). Exit 2: not settled (checks or workflow runs not finished, fork runs awaiting
approval or just approved, or a reviewer hasn't reported yet). Exit 3: a GitHub call failed; rerun. Exit 4: the head is not --approve-ci's SHA.
Exit 5: fork runs await an approval this call can't give: security-check the head, then rerun with --approve-ci SHA.
Exit 6 (final_due): the inner loop is done (docs/guides/pr-loops.md): everything else passes, but the head's slow jobs
(Desktop e2e, Android e2e, agent-upstream, the host's test suite) only deferred themselves to the final gate. Each such
workflow leaves a pending `final run: <workflow>` commit status, which is what `deferred` lists; a workflow its paths
didn't start leaves none and holds nothing. --final runs the final gate: on a final_due verdict it labels the pull
request FINAL_LABEL, which runs those workflows in full on the same head, and waits for them. When only their jobs
fail, each run on its first attempt, it reruns those runs' failed jobs once (rerun_final()): a pass is `flaky` and
holds nothing, a second failure is red. Every later push takes the label off (final-run.yml): back to the inner loop.
`mac` lists the files a Mac still has to walk (tools/mac-walk.py): code only a Mac builds, asked for by a gate run on
another system, and from then on by every gate. The inner loop is done without that walk (exit 6 too). --final starts the
slow jobs all the same and exits 7 (needs_mac) at once, so that a Mac walks while they run; run again, it waits for them,
and isn't ready before both are in. That line's `walk=` is the command that says how.
It settles only once everything is in, so one round of fixes takes all of it: every check and workflow run on the head
finished, also when one already failed, Greptile's review of the head and Codex's review. The Claude review's model
run (ADVISORY) is waited for while it runs, but its failing or never running holds nothing: a missing or refused
token, or a model that answered nothing, isn't the change's problem; the findings it did post still need handling.
REVIEW_WAIT after the head's first pull request run a silent reviewer is no longer waited for, but the head is never ready
without Greptile's score, unless Greptile is out of credits (out_of_credits(); the rule is in
docs/guides/clean-code.md#when-greptile-is-out-of-credits): then no pull request needs it, `greptile.out_of_credits` says
why it counts as that and links the evidence, and `greptile.note` is the comment to post before merging;
--require-score isn't ready without the score even then (a merge no reviewer of ours reads first). A conflict,
a moved head, a bad title or a `base_problem` settles at once. `unhandled` is listed while it waits: findings can be checked, read only,
before then.
`min_score` is 4/5, and 5/5 for a pull request into dev that touches a SENSITIVE path (`sensitive` lists them).
Every finding of Greptile, Codex and the Claude review workflow needs a reply from someone else (REVIEWERS), also one
its reviewer resolved itself. A review thread is handled once it has that reply and is resolved; a finding in
Greptile's "Comments Outside Diff" comment, which has no thread, once a pull request comment holds its link. A P0, P1
or unrated finding counts only with a reply that starts `Fixed in <sha>` (it was real) or `False positive:` (with the
evidence): there is no deferring it. `unhandled` lists what's left, the worst first, with its link and what to do.
--watch waits without waking the agent (docs/guides/clean-code.md#waiting-for-ci): it re-checks when a pull request event
arrives (`gh event listen`; every 30 s instead when that preview feature fails) and every 5 minutes regardless (a reply,
a resolved thread or a Greptile score edit sends no event), retries a failed GitHub call itself, and prints one line
only once the gate settles, the head moves, fork runs need an approval or --budget SECONDS (240: a workflow
step's prompt cache lives 5 minutes) run out; that line's `rerun=` is the exact command to run again on
exit 2 or 3 (a wrong command line exits 64). --hold SECONDS waits at most that long, and keeps a settled verdict back until a pull
request event (a reviewer answering a reply). The full state goes
to gate-<pr>.json in a temp folder of this user's (codync-gate-<uid>), each failing job's log tail (its last 60 lines, 4 KB at most) to a file beside it.
--run <id> --watch waits for one workflow run the same way (a deploy after a merge): exit 0 it succeeded, 1 it failed
(its failed jobs' log tails beside run-<id>.json), 2 the budget ran out. --approve-ci SHA pins the gate to SHA, a commit whose whole
diff has had its security check (docs/guides/security-check.md), and approves fork CI runs awaiting approval while
the PR's head is SHA.
A pull request into main (a release) also needs the iPhone's macOS checks, which pull requests into dev never run,
and the upstream agent check on every agent (RELEASE_CHECKS): until each has passed on the head commit, the gate isn't settled. A `fix:` pull request into dev
likewise needs its Prove check (.github/workflows/prove.yml), and one that changes a file PATH_CHECKS names needs that
check. `proven` says Prove saw the PR's tests fail without its fix (never for a PR that edits the check itself,
PROVE_PATHS); --require-proven isn't ready without it.
`pictures` lists the platforms whose screens a pull request into dev changes with nobody having said why yet
(docs/guides/after-code-change.md#ui-screenshots). It never holds the merge: most changes are meant, and someone looks.
`infra_failing` names the failing checks (and their job ids) whose job stopped downloading or installing, before its tests ran (kind()):
the only failures a rerun may clear. `earlier_failures` lists the red jobs of the head's earlier run attempts, each
with its kind, which a rerun turned green: `statusCheckRollup` shows only the latest attempt. Neither changes the
exit code: a `test` failure among them is red until its root cause is fixed or shown to fail on dev too.
"""

import argparse
import datetime
import fnmatch
import importlib.util
import json
import os
import pathlib
import re
import shlex
import stat
import subprocess
import sys
import tempfile
import threading
import time

spec = importlib.util.spec_from_file_location("mac_walk", pathlib.Path(__file__).with_name("mac-walk.py"))
mac_walk = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mac_walk)

REPO = "leepokai/Codync"
COMMIT_MSG = pathlib.Path(__file__).resolve().parent / "commit-msg.mjs"
GREPTILE = "greptile-apps[bot]"
CODEX = "chatgpt-codex-connector[bot]"
# Whose findings need a reply; github-actions posts the Claude review workflow's threads.
REVIEWERS = ("greptile-apps", "chatgpt-codex-connector", "github-actions")
# The severity badge each reviewer opens a finding with; a finding without one is treated as P1.
SEVERITY = re.compile(r'(?:<a href="[^"]*"><img alt="(P\d)" src="https://greptile-static-assets\.s3\.amazonaws\.com/badges/'
                      r'|\*\*<sub><sub>!\[(P\d) Badge\]\(https://img\.shields\.io/badge/)')
# A P0 or P1 ends fixed or shown wrong, nothing else; the colon keeps the reason or the sha next to the verdict.
VERDICT = re.compile(r"(?i)^\s*(fixed in `?[0-9a-f]{7,40}\b|false positive\s*:\s*\S)")
OUTSIDE = "<!-- greptile_outside_diff -->"
# One finding of the outside-diff comment: its severity badge, then "**title** `path:line` <a href=permalink>".
OUTSIDE_ITEM = re.compile(r'^- <img alt="(P\d)".*?`([^`\n]+):(\d+)`\s*<a href="(https://github\.com/[^"]+/blob/[^"]+)"', re.M)
# The first line of the comment CI lists changed screens in, and of the one that says why they changed
# (tools/ui-screenshots/report.mjs, marker()): each platform with the digest of its changes.
PICTURES = re.compile(r"\A<!-- ui-screenshots(-explained)?((?: [a-z]+:[0-9a-f]{12})*) -->")
MIN_SCORE = 4
SENSITIVE_SCORE = 5
# How long after our `@greptileai review` for the head no answer at all counts as out of credits.
ASK_WAIT = 30 * 60
ASK = re.compile(r"^\s*@greptileai review\b", re.I)
# Greptile's one notice that its credits ran out: on one pull request of the repository, not on each. The whole comment
# is matched, so one that only quotes the marker (a summary of this very file's diff) isn't a notice; reworded, it is
# no longer recognised and the ask decides.
CREDIT_PAUSE = re.compile(r"\AYour organization's [\w -]*credits are used up\..*\n<!-- greptile-credit-pause:[0-9a-f-]{36} -->\s*\Z", re.S)
# Credits come back monthly: an older notice says nothing about now.
PAUSE_DAYS = 31
# How long after the head's first pull request run a reviewer that hasn't reported is still waited for.
REVIEW_WAIT = 30 * 60
# Paths whose pull requests into dev need Greptile's 5/5 (docs/guides/clean-code.md#into-dev-through-a-pull-request):
# CI and permission config, the gate and security tooling, auth and logins, crypto, E2E and push encryption, secrets,
# the cloud and the relays. fnmatch globs: `*` also crosses `/`. A release into main keeps 4/5: each of its changes
# already passed this on dev, and a release diff touches some of these almost every time.
SENSITIVE = (
    # CI, hooks, review and permission config.
    ".github/workflows/*", "*/.github/workflows/*", ".githooks/*", ".greptile/*", "REVIEW.md", ".claude/settings.json",
    "tools/hooks/*", "osv-scanner.toml", "*.entitlements", "apps/desktop/resources/entitlements*",
    # The merge gate and security tooling.
    "tools/pr-gate*", "tools/mac-walk*", "tools/host-tests*", "tools/commit-msg*", "tools/release-gate*", "tools/release-deploy*", "tools/pr-validation*", "tools/pr-security-scan*", "tools/pr-outside-files*",
    "tools/security-scan*", "tools/*swift-plugins*", "tools/semgrep/*", ".semgrepignore", ".gitleaks.toml",
    "tools/untrusted-vm*", "tools/post-comment*", "tools/pr-prove*", "tools/temp-home*", "tools/review-issue-pr/*", "docs/guides/security-check*", "docs/guides/issue-pr-review*",
    "SECURITY.md",
    # Secrets.
    ".env.*", "docs/reference/secrets.md", "host/src/market/vault*", "*credential*", "*Credential*",
    # Auth and logins.
    "host/src/screen/peer.rs", "host/src/screen/login.rs", "apps/screen-*/*[pP]eer*",
    "*/auth.*", "*/auth/*", "*oauth*", "*OAuth*", "*login_profiles*", "*LoginProfile*", "host/src/local_api.rs",
    "apps/desktop/src/main/browser-authentication.ts",
    # Crypto, pairing, E2E and push encryption.
    "host/src/remote/*", "host/src/pair_cli.rs", "*crypto*", "*Crypto*", "*EncryptedChannel*", "*Pairing*",
    "apps/desktop/src/main/channel/*", "apps/ios/NotificationService/*", "apps/ios/App/Push.swift",
    "apps/android/app/src/main/kotlin/com/codync/android/PushService.kt", "*/core/PushRelay.kt",
    # The cloud, the relays and the network between computers.
    "cloud/*", "relay/*", "private-relay/*", "host/crates/network/*",
    # The OS sandbox that holds agents (plan threads, sandboxed bots).
    "host/crates/sandbox/*", "host/src/sandbox/*", "host/src/sandbox.rs",
    # What reaches the screen and types into it.
    "host/crates/computer/*",
    # A bot's own browser: its sign-ins, and who may drive it.
    "host/crates/browser/*", "host/src/browser/*",
)
# (workflow, job) of the checks waited for but whose failure holds no merge: the Claude review's model run, whose
# accounts may have no usable token (docs/guides/after-code-change.md#the-reviewers). The review's `post` job isn't one: a review that
# answered but whose findings weren't posted still fails.
ADVISORY = {("Claude review", "review")}
# Workflows that check a pull request's title and description, which change with no push: each run answers for the text
# its event carried (a rerun too), so on one head the newest run's answer is the one that counts (superseded()). The
# repository lint reads a line of the description (its `manual-behind`), and checks the files in full on every run.
READS_TEXT = {"PR validation", "Repository lint"}
FAILED = {"FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE", "ERROR"}
# (workflow, job) of the checks a release needs beyond dev's: the iPhone's macOS checks (kit.yml and ios-e2e.yml run only
# on pull requests into main, docs/guides/test-stack/phones-in-ci.md) and the upstream agent check with every agent,
# Cursor's real turn its own job (agent-upstream.yml, on each push to a release/* branch: docs/guides/test-stack/upstream-agents.md). A sharded job's
# checks are named "<job> · <i> of <n>" (SHARD): it has passed once each of its n shards has.
RELEASE_CHECKS = (("iOS Kit", "test"), ("iOS e2e", "iPhone simulator"), ("iOS e2e", "iphone-reconnect"),
                  ("agent-upstream", "check"), ("agent-upstream", "cursor"))
# (workflow, job) of a check a pull request into dev needs once it changes a file one of these fnmatch globs names. The
# workflow's own `paths` hold them all: the gate would wait for good for a check that never starts. The host's two run on
# a push alone, and the label's run, which cancels a push's that still goes, skips them: that passes for ci() (superseded()).
PATH_CHECKS = {("iOS lint", "swiftlint"): ("apps/ios/*.swift", "apps/ios/.swiftlint.yml"),
               **{("codync-host", job): ("host/*", ".github/workflows/host.yml") for job in ("lint", "lint for Windows")}}
SHARD = re.compile(r"^(.+) · \d+ of (\d+)$")
# A `fix:` title, whose Prove check must pass (prove.yml's own condition).
FIX = re.compile(r"(?i)^fix(\(|:|!:)")
# What decides a Prove result: a pull request that edits any of it could write its own, so it is never `proven`.
PROVE_PATHS = (".github/workflows/*", ".github/actions/*", "tools/pr-prove*", "tools/after-code-change/plan.mjs", "tools/temp-home*")
# A job failed on infrastructure when its first failed step only downloads or installs (an unnamed `uses:` or `run:`
# step is named "Run <action or command>"), or a failure annotation says a download failed (tools/ci-gradle.sh writes
# "Dependency download failed"). Everything else is `test`, a lost runner included: on the Android e2e shards that
# came from the flows themselves (docs/guides/test-stack/phones-in-ci.md).
INFRA_STEP = re.compile(r"(?i)^(set up job$|install \S|use google's maven|run (actions/(checkout|download-artifact|cache)"
                        r"|[\w./-]+/setup-[\w-]+|swatinem/rust-cache|sdkmanager)\b)")
INFRA_ANNOTATION = re.compile(r"Dependency download failed|status code 429|Too Many Requests|Could not resolve host"
                              r"|Temporary failure in name resolution")
TEST_ANNOTATION = re.compile(r"lost communication")
JOB = re.compile(r"/job/(\d+)")
RUN = re.compile(r"/actions/runs/(\d+)/")
THREADS = """query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    commits(last: 100) { nodes { commit { oid status { context(name: "%s") { state } } } } }
    timelineItems(itemTypes: [HEAD_REF_FORCE_PUSHED_EVENT], last: 1) {
      nodes { ... on HeadRefForcePushedEvent { createdAt } } }
    rebased: timelineItems(itemTypes: [BASE_REF_CHANGED_EVENT], last: 1) {
      nodes { ... on BaseRefChangedEvent { createdAt } } }
    reviewThreads(first: 100, after: $endCursor) {
      pageInfo { hasNextPage endCursor }
      nodes { isResolved path line comments(first: 100) { nodes { author { login } body url createdAt } } }
    } } } }""" % mac_walk.CONTEXT
# The commit status a slow workflow leaves while it defers its jobs to the final run, and the label that starts
# that run (desktop-e2e.yml, android-e2e.yml, agent-upstream.yml, host.yml: their `final` job, final-run.yml).
FINAL_CONTEXT = "final run: "
FINAL_LABEL = "ready-to-merge"
REVIEWED = re.compile(r"\]\(https://github\.com/[^/\s]+/[^/\s]+/commit/([0-9a-f]{40})\)")


# --watch (watch()): how long one call may wait, how often it re-checks with and without events, how long it lets a
# burst of events (several check suites ending together) settle, and the cap on each failing job's log tail.
BUDGET = 240
# A call to GitHub that hangs is a failed call: retried, never a silent stall.
GH_TIMEOUT = 60
# Exit code of a wrong command line, apart from every gate verdict.
USAGE = 64
RECHECK = 5 * 60
POLL = 30
SETTLE = 20
TAIL_LINES, TAIL_BYTES = 60, 4096
# Lines kept after a log's last `##[error]`.
AFTER_ERROR = 5
# Where the details and log tails go: a folder of this user's, never the working directory, which may be an outside
# contributor's worktree whose files (a committed `.codync` symlink) would steer the writes off it.
DETAILS = pathlib.Path(tempfile.gettempdir()) / f"codync-gate-{getattr(os, 'getuid', lambda: 'user')()}"
# Seconds past the budget the last check and the failed jobs' logs may take, all together: the budget plus this ends
# 15 s before the 5 minutes a foreground shell call gets, so the verdict is printed even when they run out (a gh call
# that hangs lasts until STOP; with no time between them the shell call ended first, with no line at all).
LOG_ROOM = 45
# When set (time.monotonic()), no call in bounded() runs past it: watch() sets it to its budget's end plus LOG_ROOM.
STOP = None
EVENTS = ("com.github.pull_request.review.submitted.v1", "com.github.pull_request.state.changed.v1",
          "com.github.pull_request.head.changed.v1", "com.github.pull_request.merge_conflict.v1",
          "com.github.pull_request.check_suite.status.changed.v1")


def bounded(*command):
    """A command's output, in the time left: one that hangs is a failed call, retried, never a stall."""
    limit = GH_TIMEOUT if STOP is None else min(GH_TIMEOUT, STOP - time.monotonic())
    if limit <= 1:
        raise subprocess.CalledProcessError(124, command, stderr="no time left in the budget")
    try:
        return subprocess.run(command, check=True, capture_output=True, text=True, timeout=limit).stdout
    except subprocess.TimeoutExpired as e:
        raise subprocess.CalledProcessError(124, e.cmd, stderr=f"{command[0]} timed out after {limit:.0f} s") from e


mac_walk.run = bounded


def gh_text(*args):
    return bounded("gh", *args)


def gh(*args):
    out = gh_text(*args)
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


def by_greptile(comment):
    return comment["user"]["login"] == GREPTILE and comment["user"].get("type") == "Bot"


def credit_pause(now):
    """Greptile's newest notice that its credits ran out, when it has posted no review on any pull request since; else
    None. Reads the repository's comments, last updated first: a review edits its pull request's summary (the score
    marker) or outside-diff comment, while a reply in a thread is neither, and it answers those without credits too.
    Whichever comes first decides, so this is one page while Greptile works. A failed call raises: never a pause."""
    since = (now - datetime.timedelta(days=PAUSE_DAYS)).strftime("%Y-%m-%dT%H:%M:%SZ")
    pause, page = None, 1
    while True:
        comments = gh("api", f"repos/{REPO}/issues/comments?sort=updated&direction=desc&since={since}&per_page=100&page={page}") or []
        for c in comments:
            # A notice edited later sits above the reviews between its creation and that edit, so read on down to it.
            if pause and c["updated_at"] < pause["created_at"]:
                return pause
            if not by_greptile(c):
                continue
            if "greptile_confidence_score:" in c["body"] or c["body"].startswith(OUTSIDE):
                return None
            if not pause and c["created_at"] >= since and CREDIT_PAUSE.match(c["body"]):
                pause = c
        if len(comments) < 100:
            return pause
        page += 1


def head_since(runs, branch, force_pushes):
    """When the head became this pull request's: its first pull_request run for the branch, or the last force push when
    that came later (one back to an earlier commit finds that commit's old runs). A commit's own date says nothing: its
    author sets it. None when no run says."""
    started = [r["created_at"] for r in runs if r["event"] == "pull_request" and r["head_branch"] == branch]
    return max([min(started), *force_pushes]) if started else None


def base_problem(base, since, changes):
    """Why nothing may merge from what ran on this head, or None. A part of a chain (docs/guides/after-code-change/splitting.md)
    opens into the branch of the part before it, where Claude, Greptile and Prove don't run and a merge wouldn't reach
    dev. Once it points at dev, what ran before that (`changes`: when the base last changed, `since`: head_since()) saw
    another base: only a push runs everything again."""
    if base not in ("dev", "main"):
        return (f"opens into {base}, not dev: once that branch's pull request is merged, `gh pr edit <n> --base dev`, "
                "merge origin/dev in and push")
    if since and any(at > since for at in changes):
        return f"its base became {base} after its checks started: merge origin/{base} in and push, so they run against it"
    return None


def writer(login):
    """Whether this GitHub user can write to the repository; "collaborator" alone also covers those who can only read."""
    return gh("api", f"repos/{REPO}/collaborators/{login}/permission")["permission"] in ("admin", "write")


def greptile_checks(rollup):
    """When each of Greptile's own checks on the head started: seconds after a push with credits, none without."""
    return [c["startedAt"] for c in rollup if "greptile" in (c.get("name") or "").lower() and c.get("startedAt")]


def unanswered(comments, threads, since, checks):
    """Our oldest `@greptileai review` comment for the head that Greptile has answered with nothing: no comment or edit
    on this pull request, no thread reply and no check of its own after it; else None. Only one of someone who can write counts."""
    if not since:
        return None
    heard = checks + [c["updated_at"] for c in comments if c["user"]["login"] == GREPTILE]
    heard += [c["createdAt"] for t in threads for c in t["comments"]["nodes"]
              if bot((c["author"] or {}).get("login")) == bot(GREPTILE)]
    return next((c for c in comments if c["created_at"] > since and not any(h >= c["created_at"] for h in heard)
                 and ASK.match(c["body"]) and c["author_association"] in ("OWNER", "MEMBER", "COLLABORATOR")
                 and writer(c["user"]["login"])), None)


def out_of_credits(comments, threads, since, now, checks=()):
    """Why Greptile counts as out of credits, or None: its own notice, else an ask left unanswered for ASK_WAIT. A check
    it started on this head after the notice (`checks`) means it is back and reviewing, its score still to come."""
    checks = list(checks)
    if (pause := credit_pause(now)) and not any(c >= pause["created_at"] for c in checks):
        return {"reason": "credits_used_up", "url": pause["html_url"], "since": pause["created_at"]}
    ask = unanswered(comments, threads, since, checks)
    if ask and (now - datetime.datetime.fromisoformat(ask["created_at"].replace("Z", "+00:00"))).total_seconds() >= ASK_WAIT:
        return {"reason": "no_answer", "url": ask["html_url"], "since": ask["created_at"]}
    return None


def skip_note(out, head):
    """The pull request comment that says why it merges without a Greptile score."""
    why = (f"its credits are used up ([its notice]({out['url']}))" if out["reason"] == "credits_used_up" else
           f"it did not answer the [review request]({out['url']}) within {ASK_WAIT // 60} minutes, so its credits count as used up")
    return f"Merging {head[:7]} without a Greptile score: {why}. Every other gate condition passed."


def bot(login):
    """GraphQL names a bot without the "[bot]" suffix REST gives it."""
    return (login or "").removesuffix("[bot]")


def codex_pending(comments):
    """Whether Codex has yet to report: no summary comment (which only it can write), or one whose code review hasn't
    finished. It reviews a pull request once, when it opens."""
    for c in reversed(comments):
        state = re.search(r"<!-- codex-review-state:v1 (\{.*?\}) -->", c["body"])
        if c["user"]["login"] == CODEX and state:
            return json.loads(state.group(1))["code_review"]["status"] not in (None, "completed", "failed")
    return True


def waited_out(since, now):
    """Whether the head became the pull request's (`since`: head_since()) over REVIEW_WAIT ago. A run dispatched on the
    commit before the pull request opened (tools/cloud-tests.mjs) says nothing: no reviewer was reading then."""
    return bool(since) and (now - datetime.datetime.fromisoformat(since.replace("Z", "+00:00"))).total_seconds() > REVIEW_WAIT


def finding(reviewer, severity, path, line, url, replies, resolved=True):
    """An `unhandled` entry, or None when the finding is handled; `replies` are the bodies others answered with."""
    serious = severity not in ("P2", "P3")
    if not replies:
        why = "no reply"
    elif serious and not any(VERDICT.match(body) for body in replies):
        why = "no reply starting `Fixed in <sha>` or `False positive:`"
    elif not resolved:
        why = "unresolved"
    else:
        return None
    how = ("check it against the code: real, fix it and reply `Fixed in <sha>: ...`; wrong, reply "
           "`False positive: ...` with the evidence (command output, file:line)" if serious else
           "reply `Fixed in <sha>: ...`, or why not with evidence (command output, file:line)")
    return {"reviewer": reviewer, "severity": severity, "path": path, "line": line, "url": url, "why": why,
            "next": how + ("; then resolve the thread" if "#discussion_r" in url else
                           "; post it as a pull request comment holding this link")}


def thread_findings(threads):
    """The reviewers' review threads not yet handled."""
    out = []
    for t in threads:
        comments = t["comments"]["nodes"]
        author = bot((comments[0]["author"] or {}).get("login")) if comments else None
        if author not in REVIEWERS:
            continue
        replies = [c["body"] for c in comments[1:]
                   if bot((c["author"] or {}).get("login")) not in ("", *REVIEWERS)]
        badge = SEVERITY.match(comments[0]["body"])
        out.append(finding(author, badge and (badge[1] or badge[2]), t["path"], t["line"], comments[0]["url"],
                           replies, t["isResolved"]))
    return [f for f in out if f]


def outside_findings(comments):
    """The findings of Greptile's outside-diff comment not yet answered. Greptile edits that one comment on each review,
    so only what it lists now counts; one it lists in a form not read here counts as unrated."""
    listed = [c for c in comments if c["user"]["login"] == GREPTILE and c["body"].startswith(OUTSIDE)]
    if not listed or "No findings outside the diff remain." in listed[-1]["body"]:
        return []
    items = [m.groups() for m in OUTSIDE_ITEM.finditer(listed[-1]["body"])]
    if len(items) < len(re.findall(r"^- <img ", listed[-1]["body"], re.M)) or not items:
        items.append((None, None, None, listed[-1]["html_url"]))
    others = [c["body"] for c in comments if bot(c["user"]["login"]) not in REVIEWERS]
    out = [finding("greptile-apps", severity, path, line and int(line), url,
                   # The whole link: `#L9` is no answer to `#L90`.
                   [body for body in others if re.search(re.escape(url) + r"(?![-\w])", body)])
           for severity, path, line, url in items]
    return [f for f in out if f]


def unhandled(threads, comments):
    """Every finding still to be dealt with, P0 and P1 first."""
    return sorted(thread_findings(threads) + outside_findings(comments), key=lambda f: f["severity"] or "P1")


def unexplained(comments):
    """The platforms whose screens changed with no comment saying why these very changes were made."""
    changed, explained = set(), set()
    for c in comments:
        if not (found := PICTURES.match(c["body"])):
            continue
        ci_wrote = bot(c["user"]["login"]) == "github-actions"
        if found[1] and not ci_wrote:
            explained |= set(found[2].split())
        elif not found[1] and ci_wrote:
            changed = set(found[2].split())
    return sorted(platform.split(":")[0] for platform in changed - explained)


def matching(paths, globs):
    """The paths one of the fnmatch `globs` names."""
    return [p for p in paths if any(fnmatch.fnmatchcase(p, g) for g in globs)]


def sensitive(paths):
    """The changed paths that make a pull request sensitive (SENSITIVE)."""
    return matching(paths, SENSITIVE)


def min_score(base, touched):
    return SENSITIVE_SCORE if base != "main" and touched else MIN_SCORE


def run_id(check):
    """The id of the Actions run a check run belongs to, 0 when it has none; a newer run has a higher one."""
    run = RUN.search(check.get("detailsUrl") or "")
    return int(run[1]) if run else 0


def superseded(check, rollup, succeeded):
    """Whether a failed check run was replaced: the same job of the same workflow succeeded on this head in a newer
    run, and after it was cancelled. Two events at once (a pull request opened, then edited) start two runs, the workflow's
    `concurrency` cancels the first, and the rollup keeps both. A job the newer run skipped counts too when that whole run
    succeeded (`succeeded`: the ids of the runs that did): alone, a skipped job holds nothing (`proven` beside a
    `Prove: N/A`, #1043). Only a cancelled run is ever left out: a failure holds whatever came after it. Except in a
    READS_TEXT workflow, where an older run checked a text since edited: however it ended and whenever (rerun, it reads
    the old text again, #1478), it is left out for the newer one."""
    run, text = run_id(check), check.get("workflowName") in READS_TEXT
    if not run or not (text or check.get("conclusion") == "CANCELLED"):
        return False
    return any(c.get("__typename") == "CheckRun"
               and (c.get("conclusion") == "SUCCESS" or (c.get("conclusion") == "SKIPPED" and run_id(c) in succeeded))
               and (c.get("workflowName"), c.get("name")) == (check.get("workflowName"), check.get("name"))
               and run_id(c) > run and (text or (c.get("completedAt") or "") >= (check.get("completedAt") or "~"))
               for c in rollup)


def final_status(check):
    """Whether a check is a slow workflow's final-run status (FINAL_CONTEXT), which deferred() reads, not ci()."""
    return check.get("__typename") == "StatusContext" and (check.get("context") or "").startswith(FINAL_CONTEXT)


def walks(commits):
    """The state of the Mac's walk (mac-walk.py) on each of these commits that has one."""
    return {c["commit"]["oid"]: walk["state"] for c in commits if (walk := (c["commit"]["status"] or {}).get("context"))}


def deferred(rollup):
    """The slow workflows that deferred their jobs to the final run on this head: a final-run status still pending."""
    return sorted(c["context"].removeprefix(FINAL_CONTEXT) for c in rollup
                  if final_status(c) and c.get("state") in ("PENDING", "EXPECTED"))


def ci(rollup, succeeded=frozenset()):
    """("pass" | "fail" | "pending", failing check names); Greptile's own check is the score, not CI, a final-run status
    is deferred()'s and the Mac's walk `mac`'s. `succeeded`: the ids of the head's workflow runs that succeeded as a whole
    (superseded())."""
    failing, pending, seen = [], False, False
    for c in rollup:
        name = c.get("name") or c.get("context") or ""
        if "greptile" in name.lower() or final_status(c) or c.get("context") == mac_walk.CONTEXT:
            continue
        seen = True
        if c.get("__typename") == "StatusContext":
            state = c.get("state")
            pending |= state in ("PENDING", "EXPECTED")
            if state in ("FAILURE", "ERROR"):
                failing.append(name)
        elif c.get("status") != "COMPLETED":
            pending = True
        elif (c.get("conclusion") in FAILED and (c.get("workflowName"), name) not in ADVISORY
              and not superseded(c, rollup, succeeded)):
            failing.append(name)
    # A failure is reported once nothing is left pending, so one round of fixes takes all of them.
    return ("pending" if pending or not seen else "fail" if failing else "pass"), failing


def kind(steps, annotations):
    """"infra" when a job failed downloading or installing before its tests ran, else "test" (INFRA_STEP)."""
    notes = [f"{a.get('title') or ''} {a.get('message') or ''}" for a in annotations
             if a.get("annotation_level") == "failure"]
    if any(TEST_ANNOTATION.search(n) for n in notes):
        return "test"
    first = next((st["name"] for st in steps if st.get("conclusion") == "failure"), "")
    return "infra" if INFRA_STEP.match(first) or any(INFRA_ANNOTATION.search(n) for n in notes) else "test"


def job_kind(job):
    """kind() of an Actions job, from its steps and its check run's annotations (the check run's id is the job's)."""
    return kind(job.get("steps") or [], gh("api", f"repos/{REPO}/check-runs/{job['id']}/annotations") or [])


def infra_failing(rollup, failing):
    """The failing checks that failed on infrastructure, each with its job: `gh run rerun --job <job>` reruns that job
    alone, where `--failed` would also rerun the run's other failed jobs, test failures included."""
    out = []
    for c in rollup:
        job = JOB.search(c.get("detailsUrl") or "")
        if c.get("name") in failing and c.get("__typename") == "CheckRun" and job:
            if job_kind(gh("api", f"repos/{REPO}/actions/jobs/{job[1]}")) == "infra":
                out.append({"check": c["name"], "job": int(job[1])})
    return out


def failing_jobs(rollup, failing):
    """Each failing check that is an Actions job, with its job id and page."""
    return [{"check": c["name"], "job": int(job[1]), "url": c["detailsUrl"]} for c in rollup
            if c.get("name") in failing and c.get("__typename") == "CheckRun" and c.get("conclusion") in FAILED
            and (c.get("workflowName"), c["name"]) not in ADVISORY and (job := JOB.search(c.get("detailsUrl") or ""))]


def earlier_failures(runs, final_runs=frozenset(), flaky=False):
    """The failed jobs of each run's attempts before its latest: a rerun that went green hides them from the rollup.
    An ADVISORY job's failure holds nothing (ci()), so an earlier one isn't listed either. A final run's (`final_runs`:
    its workflows) is `flaky` instead: the gate reran it once itself (rerun_final()), and its pass holds no merge."""
    out = []
    for r in runs:
        if (r["name"] in final_runs) != flaky:
            continue
        for attempt in range(1, r.get("run_attempt", 1)):
            jobs = gh("api", f"repos/{REPO}/actions/runs/{r['id']}/attempts/{attempt}/jobs?per_page=100",
                      "--jq", ".jobs") or []
            out += [{"check": f"{r['name']} / {j['name']}", "run": r["id"], "attempt": attempt, "kind": job_kind(j)}
                    for j in jobs
                    if j.get("conclusion") in ("failure", "timed_out") and (r["name"], j["name"]) not in ADVISORY]
    return out


def title_problems(title, base):
    """The commit rules the title breaks (none for a release into main). The title is data: env only."""
    out = subprocess.run(["node", str(COMMIT_MSG), "--title"], env={**os.environ, "PR_TITLE": title, "PR_BASE": base},
                         capture_output=True, text=True)
    if out.returncode and not out.stdout:
        raise subprocess.CalledProcessError(out.returncode, out.args, stderr=out.stderr)
    return out.stdout.splitlines()


def passed(rollup):
    """The (workflow, job) of each check run that succeeded."""
    return {(c.get("workflowName"), c.get("name")) for c in rollup
            if c.get("__typename") == "CheckRun" and c.get("conclusion") == "SUCCESS"}


def missing(rollup, base, title="", changed=()):
    """The checks a pull request into `base` needs that haven't passed yet ("workflow / job"), by its title and the files
    it `changed`."""
    done = passed(rollup)
    if base != "main":
        needs = [("Prove", "prove")] if FIX.match(title) else []
        needs += [check for check, globs in PATH_CHECKS.items() if matching(changed, globs)]
        return [f"{w} / {j}" for w, j in needs if (w, j) not in done]
    runs = [c for c in rollup if c.get("__typename") == "CheckRun"]
    shards = {(c.get("workflowName"), m[1]): int(m[2]) for c in runs if (m := SHARD.match(c.get("name") or ""))}
    names = [(w, [f"{j} · {i} of {shards[w, j]}" for i in range(1, shards[w, j] + 1)] if (w, j) in shards else [j])
             for w, j in RELEASE_CHECKS]
    return [f"{w} / {name}" for w, jobs in names for name in jobs if (w, name) not in done]


def proven(rollup, paths):
    """Whether CI saw the pull request's tests fail without its fix."""
    return ("Prove", "proven") in passed(rollup) and not matching(paths, PROVE_PATHS)


def busy(s):
    """Whether a check or reviewer is still at work on the head: what a push would cut short (tools/push-guard.py).
    Greptile out of credits (state()'s out_of_credits) is waited for no longer, nor is one silent past REVIEW_WAIT on a
    head whose checks failed: decide() settles that head as not ready, and its fix is a push. So is a `base_problem`'s."""
    if s["base_problem"]:
        return False
    g = s["greptile"]
    silent = not (g["current"] or g.get("out_of_credits")) and not (s["waited_out"] and s["ci"] == "fail")
    return bool(s["ci"] == "pending" or s["running"] or s["approved"] or s.get("reran") or (s["deferred"] and s["labeled"])
                or silent or (s["codex_pending"] and not s["waited_out"]))


def finished(s):
    """Whether every check and workflow run on the head has ended, the final run its label started included."""
    return (s["ci"] != "pending" and not s["running"] and not s["awaiting_approval"]
            and not (s["deferred"] and s["labeled"]))


def decide(s):
    """(ready, settled, final_due) from a gathered state. final_due: everything passes but a Mac's walk, or the slow jobs
    the head deferred to its final run, not yet started (no FINAL_LABEL): the inner loop is done."""
    if s["head_moved"] or s["mergeable"] == "CONFLICTING" or s["title_problems"] or s["base_problem"]:
        return False, True, False
    # Runs approved or rerun by this call haven't started yet, whatever the rollup says.
    if s["approved"] or s.get("reran"):
        return False, False, False
    checks_in = finished(s)
    ci_done = checks_in and s["ci"] == "pass" and not s["missing"] and s["mergeable"] == "MERGEABLE"
    g = s["greptile"]
    # Out of credits, its report won't come and isn't needed. A score for this head always decides, however it came.
    reported = g["current"] or bool(g["out_of_credits"])
    scored = g["score"] >= s["min_score"] if g["current"] else reported and not s["require_score"]
    reviews_in = (reported and not s["codex_pending"]) or s["waited_out"]
    passes = (ci_done and reviews_in and scored and not s["unhandled"]
              and (s["proven"] or not s["require_proven"]))
    settled = reviews_in and ((ci_done and reported) or (checks_in and s["ci"] == "fail"))
    due = s["mac"] or (s["deferred"] and not s["labeled"])
    return passes and not s["deferred"] and not s["mac"], settled, passes and bool(due)


def judge(s):
    """Set the state's verdict (decide()) in place, and return it."""
    s["ready"], s["settled"], s["final_due"] = decide(s)
    return s


def exit_code(s):
    if "error" in s:
        return 3
    if s["head_moved"]:
        return 4
    if not s["settled"] and s["awaiting_approval"]:
        return 5
    # The inner loop is done: what --final starts the final run on.
    if s.get("final_due"):
        return 7 if s["final"] and s["mac"] else 6
    return 0 if s["ready"] else 1 if s["settled"] else 2


def state(pr, expected, require_proven=False, require_score=False, final=False):
    view = gh("pr", "view", str(pr), "--repo", REPO, "--json", "headRefOid,headRefName,baseRefName,title,mergeable,statusCheckRollup,labels")
    head = view["headRefOid"]
    runs = gh("api", f"repos/{REPO}/actions/runs?head_sha={head}&per_page=100",
              "--jq", "[.workflow_runs[] | {id, name, status, conclusion, created_at, run_attempt, event, head_branch}]") or []
    # A fork run awaiting approval reads status "completed", conclusion "action_required"; approved, it is queued.
    waiting = [r["id"] for r in runs if r["conclusion"] == "action_required"]
    running = [r["id"] for r in runs if r["status"] != "completed"]
    approved = []
    if waiting and expected == head:
        for run in waiting:
            gh("api", "-X", "POST", f"repos/{REPO}/actions/runs/{run}/approve")
        approved, waiting = waiting, []
    checks, failing = ci(view["statusCheckRollup"], {r["id"] for r in runs if r["conclusion"] == "success"})
    final_runs = ran_final(view["statusCheckRollup"])
    if checks == "pass" and not running and (unran := skipped_final(view["statusCheckRollup"])):
        checks, failing = "fail", failing + unran
    pages = gh("api", "--paginate", "--slurp", f"repos/{REPO}/issues/{pr}/comments")
    comments = [c for page in pages for c in page]
    owner, name = REPO.split("/")
    pulls = gh("api", "graphql", "--paginate", "--slurp", "-F", f"owner={owner}", "-F", f"name={name}",
                 "-F", f"number={pr}", "-f", f"query={THREADS}") or []
    pulls = [page["data"]["repository"]["pullRequest"] for page in pulls]
    walked = walks(pulls[0]["commits"]["nodes"])
    threads = [t for p in pulls for t in p["reviewThreads"]["nodes"]]
    # A release into main keeps MIN_SCORE whatever it touches (SENSITIVE), so its files aren't read.
    files = [] if view["baseRefName"] == "main" else [
        f for page in gh("api", "--paginate", "--slurp", f"repos/{REPO}/pulls/{pr}/files?per_page=100")
        for f in page]
    # A rename counts by its old path too: moving a sensitive file away is a change to it.
    paths = [p for f in files for p in (f["filename"], f.get("previous_filename")) if p]
    touched = sensitive(paths)
    # Without a run on the head, nothing a picture can show is left in the diff: the list of changed screens is an older
    # head's. A release only gathers changes whose own pull requests said why.
    pictured = view["baseRefName"] != "main" and any(r["name"] == "UI screenshots" for r in runs)
    now = datetime.datetime.now(datetime.timezone.utc)
    pushes, rebased = ([e["createdAt"] for p in pulls for e in p[field]["nodes"]] for field in ("timelineItems", "rebased"))
    since = head_since(runs, view["headRefName"], pushes)
    s = {"pr": pr, "head": head, "head_moved": bool(expected) and head != expected, "mergeable": view["mergeable"],
         "ci": checks, "failing": failing, "failing_jobs": failing_jobs(view["statusCheckRollup"], failing), "infra_failing": infra_failing(view["statusCheckRollup"], failing),
         "earlier_failures": earlier_failures(runs, final_runs), "flaky": earlier_failures(runs, final_runs, flaky=True),
         # Not a deleted file, nor the old path of a moved one: neither can break a rule, nor surely starts its check.
         "missing": missing(view["statusCheckRollup"], view["baseRefName"], view["title"],
                            [f["filename"] for f in files if f.get("status") != "removed"]),
         "title_problems": title_problems(view["title"], view["baseRefName"]),
         "base_problem": base_problem(view["baseRefName"], since, rebased),
         "proven": proven(view["statusCheckRollup"], paths), "require_proven": require_proven, "require_score": require_score,
         "running": running, "awaiting_approval": waiting, "approved": approved,
         "deferred": deferred(view["statusCheckRollup"]), "final": final,
         "mac": mac_walk.waiting(head, walked) if view["baseRefName"] == "dev" else [],
         "labeled": FINAL_LABEL in {label["name"] for label in view.get("labels") or []}, "reran": [],
         "greptile": {**greptile(comments, head), "out_of_credits": None, "note": None}, "codex_pending": codex_pending(comments),
         "waited_out": waited_out(since, now),
         "sensitive": touched, "min_score": min_score(view["baseRefName"], touched),
         "unhandled": unhandled(threads, comments), "pictures": unexplained(comments) if pictured else []}
    # Only when it can decide something: the notice may lie pages back in the repository's comments.
    if finished(s) and not approved and not s["greptile"]["current"]:
        out = out_of_credits(comments, threads, since, now, greptile_checks(view["statusCheckRollup"]))
        s["greptile"].update(out_of_credits=out, note=skip_note(out, head) if out else None)
    if s["mac"] and expected == head and head not in walked:
        mac_walk.say(head, "pending", f"Waits for a Mac: {mac_walk.shown(s['mac'])}")
    judge(s)
    if final and s["final_due"] and s["deferred"] and not s["labeled"]:
        start_final(pr)
        s["labeled"] = True
        # A Mac's walk that is missing is said now, not once the slow jobs are in: it runs beside them.
        if not s["mac"]:
            judge(s)
    elif final and s["settled"] and s["ci"] == "fail":
        s["reran"] = rerun_final(view["statusCheckRollup"], failing, runs, final_runs)
        judge(s)
    return s


def start_final(pr):
    """Label the pull request FINAL_LABEL: the slow workflows' `labeled` run is its final run."""
    gh("api", "-X", "POST", f"repos/{REPO}/issues/{pr}/labels", "-f", f"labels[]={FINAL_LABEL}")


def ran_final(rollup):
    """The workflows whose final run ran on this head: their final-run status says success."""
    return {c["context"].removeprefix(FINAL_CONTEXT) for c in rollup if final_status(c) and c.get("state") == "SUCCESS"}


def skipped_final(rollup):
    """The final run's failures that no job shows: a final-run status that says it ran, whose run (the status's link)
    finished with no job of its own, beside the `final` job that decides, succeeded on this head. Its slow jobs were
    skipped, so the status alone proves nothing; a success from another run of that workflow (the push run's lint)
    doesn't count either."""
    done = {run_id(c) for c in rollup if c.get("__typename") == "CheckRun" and c.get("conclusion") == "SUCCESS"
            and not (c.get("name") or "").startswith("final")} - {0}
    return sorted(f"{c['context']} (no slow job ran)" for c in rollup
                  if final_status(c) and c.get("state") == "SUCCESS" and status_run(c) not in done)


def status_run(status):
    """The id of the Actions run a final-run status links to, 0 when it links none."""
    run = re.search(r"/actions/runs/(\d+)$", status.get("targetUrl") or "")
    return int(run[1]) if run else 0


def rerun_final(rollup, failing, runs, final_runs):
    """A final run that failed only in its slow jobs, each run on its first attempt, reruns those runs' failed jobs once,
    to tell a flaky failure from a real one (docs/guides/pr-loops.md#the-outer-loop-final-gate): the run ids it reran,
    else none. A failure anywhere else, or in a run already rerun, is real."""
    attempt = {r["id"]: (r["run_attempt"], r["status"]) for r in runs}
    workflow = {c["name"]: c.get("workflowName") for c in rollup if c.get("__typename") == "CheckRun"}
    jobs = failing_jobs(rollup, failing)
    reruns = sorted({run_id({"detailsUrl": j["url"]}) for j in jobs})
    if (len(jobs) != len(failing) or any(workflow.get(j["check"]) not in final_runs for j in jobs)
            or any(attempt.get(run) != (1, "completed") for run in reruns)):
        return []
    for run in reruns:
        gh("api", "-X", "POST", f"repos/{REPO}/actions/runs/{run}/rerun-failed-jobs")
    return reruns


STATUS = {0: "ready", 1: "not_ready", 2: "waiting", 3: "error", 4: "head_moved", 5: "awaiting_approval", 6: "final_due", 7: "needs_mac"}
# The most failing checks the line names; the details file has them all.
SHOWN = 5


def tail(text, lines=TAIL_LINES, limit=TAIL_BYTES):
    """A log's `lines` lines that end a few past its last `##[error]` (the job's own cleanup comes after it), else its
    last ones, cut to their last `limit` bytes at a line start."""
    all_lines = text.splitlines()
    errors = [i for i, line in enumerate(all_lines) if "##[error]" in line]
    end = min(len(all_lines), errors[-1] + 1 + AFTER_ERROR) if errors else len(all_lines)
    out = "\n".join(all_lines[max(0, end - lines):end]).encode()
    if len(out) > limit:
        out = out[-limit:]
        out = out[out.find(b"\n") + 1:] if b"\n" in out[:-1] else out
    return out.decode(errors="ignore")


# `gh run view --log-failed` starts each line with the job, the step and a timestamp: bytes the tail is better spent on.
LOG_PREFIX = re.compile(r"^[^\t\n]*\t[^\t\n]*\t(\d{4}-\d\d-\d\dT[\d:.]+Z )?", re.M)


def details_dir():
    """DETAILS, made private to this user: a symlink or someone else's folder there is refused, never written through."""
    DETAILS.mkdir(mode=0o700, exist_ok=True)
    st = os.lstat(DETAILS)
    if not stat.S_ISDIR(st.st_mode) or (hasattr(os, "getuid") and st.st_uid != os.getuid()):
        raise SystemExit(f"pr-gate.py: {DETAILS} is not a folder of this user's; remove it")
    return DETAILS


def save_logs(stem, jobs):
    """Each failed job's log tail (its failed steps) in a file beside the details: [{check, job, path}]. The downloads
    share the time left before STOP; a log with no time left says where to read it."""
    out = []
    for j in jobs:
        try:
            text = gh_text("run", "view", "--repo", REPO, "--job", str(j["job"]), "--log-failed")
        except subprocess.CalledProcessError as e:
            text = f"(log not read: {(e.stderr or str(e)).strip()}; open {j['url']})"
        path = DETAILS / f"{stem}-job{j['job']}.log"
        path.write_text(tail(LOG_PREFIX.sub("", text)) + "\n")
        out.append({"check": j["check"], "job": j["job"], "path": str(path)})
    return out


def quoted(text):
    """A value of the one-line report: one line, in double quotes it can't close."""
    return '"' + " ".join(str(text).split()).replace('"', "'") + '"'


def failing_field(names, logs):
    """Each failing check with its log tail file (a check with no Actions job, a status, has none)."""
    pairs = [(log["check"], log["path"]) for log in logs]
    pairs += [(name, "no log") for name in names if name not in {log["check"] for log in logs}]
    shown = [f"{name} -> {path}" for name, path in pairs[:SHOWN]]
    more = [f"+{len(pairs) - SHOWN} more"] if len(pairs) > SHOWN else []
    return quoted("; ".join(shown + more))


def waiting_on(s):
    """What an unsettled gate still waits for."""
    out = ["ci"] if s["ci"] == "pending" or s["running"] or s["approved"] else []
    out += ["missing"] if s["missing"] else []
    out += ["rerun"] if s.get("reran") else []
    out += ["final-run"] if s["deferred"] and s["labeled"] else []
    out += ["greptile"] if not s["greptile"]["current"] and not s["greptile"]["out_of_credits"] else []
    out += ["codex"] if s["codex_pending"] and not s["waited_out"] else []
    return ",".join(out + (["mergeable"] if s["mergeable"] == "UNKNOWN" else [])) or "reviews"


def holding(s):
    """Why a settled gate isn't ready."""
    g = s["greptile"]
    out = ["conflict"] if s["mergeable"] == "CONFLICTING" else []
    out += ["title"] if s["title_problems"] else []
    out += ["base"] if s["base_problem"] else []
    out += ["ci"] if s["ci"] == "fail" else []
    needed = s["require_score"] or not g["out_of_credits"]
    out += ["score"] if (g["score"] < s["min_score"] if g["current"] else needed) else []
    out += ["unhandled"] if s["unhandled"] else []
    return ",".join(out + (["unproven"] if s["require_proven"] and not s["proven"] else []))


def gate_line(s, code, details, rerun):
    """The one line --watch prints: the verdict and the numbers that decide the next step; the rest is in `details`."""
    parts = [f"GATE {STATUS[code]}", f"pr={s['pr']}"]
    if "error" in s:
        parts.append(f"error={quoted(s['error'][:200])}")
    else:
        g = s["greptile"]
        parts += [f"head={s['head'][:7]}", f"ci={s['ci']}",
                  f"score={g['score'] if g['current'] else '-'}/{s['min_score']}", f"unhandled={len(s['unhandled'])}"]
        if g["out_of_credits"]:
            parts.append(f"greptile=skipped:{g['out_of_credits']['reason']}")
        if code == 1:
            parts.append(f"why={holding(s)}")
        if s["failing"]:
            parts.append(f"failing={failing_field(s['failing'], s.get('logs', []))}")
        if code == 2:
            parts.append(f"waiting={waiting_on(s)}")
            if s["missing"]:
                # With nothing else at work it won't come: the head is older than its workflow, or a label put on by hand
                # cancelled it.
                idle = s["ci"] == "pass" and not s["running"]
                hint = " (no run of it is coming: merge origin/dev in and push)" if idle else ""
                parts.append(f"missing={quoted(','.join(s['missing']) + hint)}")
        if s["deferred"]:
            parts.append(f"deferred={quoted(','.join(s['deferred']))}")
        if s["mac"]:
            parts.append(f"mac={quoted(mac_walk.shown(s['mac']))}")
        if s.get("pictures"):
            parts.append(f"pictures=unexplained:{','.join(s['pictures'])}")
    parts.append(f"details={details}")
    if code in (2, 3):
        parts.append(f"rerun={quoted(rerun)}")
    if code == 7:
        parts.append(f"walk={quoted('python3 tools/mac-walk.py ' + str(s['pr']))}")
    return " ".join(parts)


class Listener:
    """`gh event listen` on the pull request, only a hint to re-check sooner: events carry nothing the gate reads, and
    some changes send none. When it can't run or its stream ends (a preview feature, off for some accounts), `alive`
    turns false and watch() polls instead."""

    def __init__(self, command):
        self.hit = threading.Event()
        self.heard = False
        self.alive = True
        try:
            self.proc = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                         stderr=subprocess.DEVNULL, text=True)
        except OSError:
            self.proc, self.alive = None, False
            return
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for _ in self.proc.stdout:
            self.hit.set()
        self.alive = False
        self.hit.set()

    def wait(self, seconds):
        """Up to `seconds`, less once an event arrives (then SETTLE more, so a burst of events re-checks once)."""
        if not self.alive:
            time.sleep(seconds)
            return
        end = time.monotonic() + seconds
        if self.hit.wait(seconds) and self.alive:
            self.heard = True
            time.sleep(max(0.0, min(SETTLE, end - time.monotonic())))
        self.hit.clear()

    def stop(self):
        if self.proc and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(5)
            except subprocess.TimeoutExpired:
                self.proc.kill()


def listener(pr):
    return Listener(["gh", "event", "listen", "--resource", f"https://github.com/{REPO}/pull/{pr}",
                     "--event", ",".join(EVENTS), "--follow"])


def watch(pr, expected, require_proven, budget, events, rerun, out=sys.stdout, hold=0, require_score=False, final=False):
    """Wait, silent, until the gate settles, the head moves, fork runs need an approval or `budget` seconds pass; then
    write the details and print one line. A failed GitHub call is retried here, never reported mid-budget. `hold`: the
    whole wait lasts at most that many seconds, and a settled verdict waits in it for an event (a reviewer answering a
    reply) before a last check."""
    global STOP
    start = time.monotonic()
    deadline = start + (min(budget, hold) if hold else budget)
    STOP = deadline + LOG_ROOM
    while True:
        try:
            s = state(pr, expected, require_proven, require_score, final)
        except subprocess.CalledProcessError as e:
            s = {"pr": pr, "error": (e.stderr or str(e)).strip()}
        code = exit_code(s)
        left = deadline - time.monotonic()
        if hold and code in (0, 1, 6, 7) and not events.heard and left > 0:
            # A stream that drops is no answer: wait out the rest of the hold.
            while not events.heard and (left := deadline - time.monotonic()) > 0:
                events.wait(left)
            hold = 0
            continue
        if code not in (2, 3) or left <= 0:
            break
        events.wait(min(RECHECK if code == 2 and events.alive else POLL, left))
    details = details_dir() / f"gate-{pr}.json"
    s["logs"] = save_logs(f"gate-{pr}", s["failing_jobs"]) if code == 1 else []
    s["events"] = "listening" if events.alive else "polling"
    details.write_text(json.dumps(s, indent=2) + "\n")
    print(gate_line(s, code, details, rerun), file=out)
    return code


def run_state(run):
    r = gh("api", f"repos/{REPO}/actions/runs/{run}", "--jq", "{id, name, status, conclusion, html_url, head_sha}")
    failed = []
    if r["status"] == "completed" and r["conclusion"] != "success":
        jobs = gh("api", f"repos/{REPO}/actions/runs/{run}/jobs?per_page=100", "--jq", ".jobs") or []
        failed = [{"check": j["name"], "job": j["id"], "url": j["html_url"]} for j in jobs
                  if j.get("conclusion") in ("failure", "timed_out", "cancelled")]
    return {**r, "failing_jobs": failed}


def watch_run(run, budget, rerun, out=sys.stdout):
    """--run: wait for one workflow run to finish, polling inside (runs send no event here), then print one line."""
    global STOP
    deadline = time.monotonic() + budget
    STOP = deadline + LOG_ROOM
    while True:
        try:
            s = run_state(run)
        except subprocess.CalledProcessError as e:
            s = {"id": run, "error": (e.stderr or str(e)).strip()}
        done = s.get("status") == "completed"
        left = deadline - time.monotonic()
        if done or left <= 0:
            break
        time.sleep(min(POLL, left))
    code = 3 if "error" in s else 2 if not done else 0 if s["conclusion"] == "success" else 1
    details = details_dir() / f"run-{run}.json"
    s["logs"] = save_logs(f"run-{run}", s["failing_jobs"]) if code == 1 else []
    details.write_text(json.dumps(s, indent=2) + "\n")
    parts = [f"RUN {s['conclusion'] if done else STATUS[code]}", f"run={run}"]
    if "error" in s:
        parts.append(f"error={quoted(s['error'][:200])}")
    else:
        parts += [f"name={quoted(s['name'])}", f"url={s['html_url']}"]
    if s["logs"]:
        parts.append(f"failing={failing_field([], s['logs'])}")
    parts.append(f"details={details}")
    if code in (2, 3):
        parts.append(f"rerun={quoted(rerun)}")
    print(" ".join(parts), file=out)
    return code


class Parser(argparse.ArgumentParser):
    def error(self, message):
        """A wrong command line exits USAGE, never 2: exit 2 means "still waiting, run it again"."""
        self.print_usage(sys.stderr)
        print(f"pr-gate.py: error: {message}", file=sys.stderr)
        sys.exit(USAGE)


def main():
    p = Parser(description=__doc__.splitlines()[0])
    p.add_argument("pr", type=int, nargs="?")
    p.add_argument("--run", type=int, metavar="ID")
    p.add_argument("--watch", action="store_true")
    p.add_argument("--budget", type=int, metavar="SECONDS")
    p.add_argument("--hold", type=int, default=0, metavar="SECONDS")
    p.add_argument("--approve-ci", metavar="SHA")
    p.add_argument("--require-proven", action="store_true")
    p.add_argument("--final", action="store_true")
    p.add_argument("--require-score", action="store_true")
    a = p.parse_args()
    if (a.pr is None) == (a.run is None):
        p.error("give a pull request number or --run <id>")
    if (a.run is not None or a.budget is not None or a.hold) and not a.watch:
        p.error("--run, --budget and --hold need --watch")
    rerun = shlex.join(["python3", str(pathlib.Path(sys.argv[0]).resolve()), *sys.argv[1:]])
    budget = BUDGET if a.budget is None else a.budget
    if a.run is not None:
        sys.exit(watch_run(a.run, budget, rerun))
    if a.watch:
        events = listener(a.pr)
        try:
            sys.exit(watch(a.pr, a.approve_ci, a.require_proven, budget, events, rerun, hold=a.hold, require_score=a.require_score, final=a.final))
        finally:
            events.stop()
    try:
        s = state(a.pr, a.approve_ci, a.require_proven, a.require_score, a.final)
    except subprocess.CalledProcessError as e:
        s = {"pr": a.pr, "error": (e.stderr or str(e)).strip()}
    print(json.dumps(s, indent=2))
    sys.exit(exit_code(s))


if __name__ == "__main__":
    main()
