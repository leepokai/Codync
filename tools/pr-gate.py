#!/usr/bin/env python3
"""Merge gate for a pull request: CI on its head commit, Greptile's confidence score for that same commit, and every
reviewer's finding answered.

python3 tools/pr-gate.py <pr> [--watch [--budget SECONDS]] [--approve-ci SHA] [--require-proven] [--final]
python3 tools/pr-gate.py --run <run id> --watch [--budget SECONDS]

Prints one JSON object (with --watch, one GATE line: watch() below). Exit 0: ready (mergeable, CI passed, Greptile scored the head commit `min_score` or higher,
nothing `unhandled`, no `title_problems`). Exit 1: settled but not ready (a check failed, a conflict with the
base, a title into dev that isn't a Conventional Commit subject (tools/commit-msg.mjs), the score is lower, or a finding
is unhandled). Exit 2: not settled (checks or workflow runs not finished, fork runs awaiting approval or just approved,
or a reviewer hasn't reported yet). Exit 3: a GitHub call failed; rerun. Exit 4: the head is not --approve-ci's SHA.
Exit 5: fork runs await an approval this call can't give: security-check the head, then rerun with --approve-ci SHA.
Exit 6 (final_due): the inner loop is done (docs/guides/pr-loops.md): everything else passes, but the head's slow jobs
(Desktop e2e, Android e2e, agent-upstream, the host's test suite) only deferred themselves to the final gate. Each such
workflow leaves a pending `final run: <workflow>` commit status, which is what `deferred` lists; a workflow its paths
didn't start leaves none and holds nothing. --final runs the final gate: on a final_due verdict it labels the pull
request FINAL_LABEL, which runs those workflows in full on the same head, and waits for them. When only their jobs
fail, each run on its first attempt, it reruns those runs' failed jobs once (rerun_final()): a pass is `flaky` and
holds nothing, a second failure is red. Every later push takes the label off (final-run.yml): back to the inner loop.
It settles only once everything is in, so one round of fixes takes all of it: every check and workflow run on the head
finished, also when one already failed, Greptile's review of the head and Codex's review. The Claude review's model
run (ADVISORY) is waited for while it runs, but its failing or never running holds nothing: a missing or refused
token, or a model that answered nothing, isn't the change's problem; the findings it did post still need handling.
REVIEW_WAIT after the head's first run a silent reviewer is no longer waited for, but the head is never ready
without Greptile's score. A conflict, a moved head or a bad title settles at once. `unhandled` is listed while it
waits: findings can be checked, read only, before then.
`min_score` is 4/5, and 5/5 for a pull request into dev that touches a SENSITIVE path (`sensitive` lists them).
Every finding of Greptile, Codex and the Claude review workflow needs a reply from someone else (REVIEWERS), also one
its reviewer resolved itself. A review thread is handled once it has that reply and is resolved; a finding in
Greptile's "Comments Outside Diff" comment, which has no thread, once a pull request comment holds its link. A P0, P1
or unrated finding counts only with a reply that starts `Fixed in <sha>` (it was real) or `False positive:` (with the
evidence): there is no deferring it. `unhandled` lists what's left, the worst first, with its link and what to do.
--watch waits without waking the agent (docs/guides/clean-code.md#waiting-for-ci): it re-checks when a pull request event
arrives (`gh event listen`; every 30 s instead when that preview feature fails) and every 5 minutes regardless (a reply,
a resolved thread or a Greptile score edit sends no event), retries a failed GitHub call itself, and prints one line
only once the gate settles, the head moves, fork runs need an approval or --budget SECONDS (480: a foreground shell
call's 10 minutes, with room for the last check and the logs) run out; that line's `rerun=` is the exact command to run again on
exit 2 or 3 (a wrong command line exits 64). --hold SECONDS waits at most that long, and keeps a settled verdict back until a pull
request event (a reviewer answering a reply). The full state goes
to gate-<pr>.json in a temp folder of this user's (codync-gate-<uid>), each failing job's log tail (its last 60 lines, 4 KB at most) to a file beside it.
--run <id> --watch waits for one workflow run the same way (a deploy after a merge): exit 0 it succeeded, 1 it failed
(its failed jobs' log tails beside run-<id>.json), 2 the budget ran out. --approve-ci SHA pins the gate to SHA, a commit whose whole
diff has had its security check (docs/guides/security-check.md), and approves fork CI runs awaiting approval while
the PR's head is SHA.
A pull request into main (a release) also needs the iPhone's macOS checks, which pull requests into dev never run,
and the upstream agent check on every agent (RELEASE_CHECKS): until each has passed on the head commit, the gate isn't settled. A `fix:` pull request into dev
likewise needs its Prove check (.github/workflows/prove.yml). `proven` says that check saw the PR's tests fail without
its fix (never for a PR that edits the check itself, PROVE_PATHS); --require-proven isn't ready without it.
`infra_failing` names the failing checks (and their job ids) whose job stopped downloading or installing, before its tests ran (kind()):
the only failures a rerun may clear. `earlier_failures` lists the red jobs of the head's earlier run attempts, each
with its kind, which a rerun turned green: `statusCheckRollup` shows only the latest attempt. Neither changes the
exit code: a `test` failure among them is red until its root cause is fixed or shown to fail on dev too.
"""

import argparse
import datetime
import fnmatch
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
MIN_SCORE = 4
SENSITIVE_SCORE = 5
# How long after the head's first workflow run a reviewer that hasn't reported is still waited for.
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
    "tools/pr-gate*", "tools/commit-msg*", "tools/release-gate*", "tools/release-deploy*", "tools/pr-validation*", "tools/pr-security-scan*", "tools/pr-outside-files*",
    "tools/security-scan*", "tools/semgrep/*", ".semgrepignore", ".gitleaks.toml",
    "tools/untrusted-vm*", "tools/post-comment*", "tools/pr-prove*", "tools/temp-home*", "tools/review-issue-pr/*", "docs/guides/security-check.md", "docs/guides/issue-pr-review.md",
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
)
# (workflow, job) of the checks waited for but whose failure holds no merge: the Claude review's model run, whose
# accounts may have no usable token (docs/guides/after-code-change.md#the-reviewers). Its `post` job isn't one: a
# review that answered but whose findings weren't posted still fails.
ADVISORY = {("Claude review", "review")}
FAILED = {"FAILURE", "CANCELLED", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE", "ERROR"}
# (workflow, job) of the checks a release needs beyond dev's: the iPhone's macOS checks (kit.yml and ios-e2e.yml run only
# on pull requests into main, docs/guides/test-stack.md#phones-in-ci) and the upstream agent check with every agent,
# Cursor's real turn its own job (agent-upstream.yml, on each push to a release/* branch: docs/guides/test-stack.md#upstream-agents). A sharded job's
# checks are named "<job> · <i> of <n>" (SHARD): it has passed once each of its n shards has.
RELEASE_CHECKS = (("iOS Kit", "test"), ("iOS e2e", "iPhone simulator"), ("iOS e2e", "iphone-reconnect"),
                  ("agent-upstream", "check"), ("agent-upstream", "cursor"))
SHARD = re.compile(r"^(.+) · \d+ of (\d+)$")
# A `fix:` title, whose Prove check must pass (prove.yml's own condition).
FIX = re.compile(r"(?i)^fix(\(|:|!:)")
# What decides a Prove result: a pull request that edits any of it could write its own, so it is never `proven`.
PROVE_PATHS = (".github/workflows/*", ".github/actions/*", "tools/pr-prove*", "tools/after-code-change/plan.mjs", "tools/temp-home*")
# A job failed on infrastructure when its first failed step only downloads or installs (an unnamed `uses:` or `run:`
# step is named "Run <action or command>"), or a failure annotation says a download failed (tools/ci-gradle.sh writes
# "Dependency download failed"). Everything else is `test`, a lost runner included: on the Android e2e shards that
# came from the flows themselves (docs/guides/test-stack.md#phones-in-ci).
INFRA_STEP = re.compile(r"(?i)^(set up job$|install \S|use google's maven|run (actions/(checkout|download-artifact|cache)"
                        r"|[\w./-]+/setup-[\w-]+|swatinem/rust-cache|sdkmanager)\b)")
INFRA_ANNOTATION = re.compile(r"Dependency download failed|status code 429|Too Many Requests|Could not resolve host"
                              r"|Temporary failure in name resolution")
TEST_ANNOTATION = re.compile(r"lost communication")
JOB = re.compile(r"/job/(\d+)")
RUN = re.compile(r"/actions/runs/(\d+)/")
THREADS = """query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    reviewThreads(first: 100, after: $endCursor) {
      pageInfo { hasNextPage endCursor }
      nodes { isResolved path line comments(first: 100) { nodes { author { login } body url } } }
    } } } }"""
# The commit status a slow workflow leaves while it defers its jobs to the final run, and the label that starts
# that run (desktop-e2e.yml, android-e2e.yml, agent-upstream.yml, host.yml: their `final` job, final-run.yml).
FINAL_CONTEXT = "final run: "
FINAL_LABEL = "ready-to-merge"
REVIEWED = re.compile(r"\]\(https://github\.com/[^/\s]+/[^/\s]+/commit/([0-9a-f]{40})\)")


# --watch (watch()): how long one call may wait, how often it re-checks with and without events, how long it lets a
# burst of events (several check suites ending together) settle, and the cap on each failing job's log tail.
BUDGET = 480
# A gh call that hangs is a failed call: retried, never a silent stall.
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
# Seconds past the budget the last check and the failed jobs' logs may take, all together: the budget plus this stays
# inside a foreground shell call's 10 minutes, and the verdict is printed even when they run out.
LOG_ROOM = 60
# When set (time.monotonic()), no gh call runs past it: watch() sets it to its budget's end plus LOG_ROOM.
STOP = None
EVENTS = ("com.github.pull_request.review.submitted.v1", "com.github.pull_request.state.changed.v1",
          "com.github.pull_request.head.changed.v1", "com.github.pull_request.merge_conflict.v1",
          "com.github.pull_request.check_suite.status.changed.v1")


def gh_text(*args):
    limit = GH_TIMEOUT if STOP is None else min(GH_TIMEOUT, STOP - time.monotonic())
    if limit <= 1:
        raise subprocess.CalledProcessError(124, ["gh", *args], stderr="no time left in the budget")
    try:
        return subprocess.run(["gh", *args], check=True, capture_output=True, text=True, timeout=limit).stdout
    except subprocess.TimeoutExpired as e:
        raise subprocess.CalledProcessError(124, e.cmd, stderr=f"gh timed out after {limit:.0f} s") from e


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


def waited_out(runs, now):
    """Whether the head's first workflow run is over REVIEW_WAIT old."""
    started = [datetime.datetime.fromisoformat(r["created_at"].replace("Z", "+00:00")) for r in runs]
    return bool(started) and (now - min(started)).total_seconds() > REVIEW_WAIT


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


def sensitive(paths):
    """The changed paths that make a pull request sensitive (SENSITIVE)."""
    return [p for p in paths if any(fnmatch.fnmatchcase(p, g) for g in SENSITIVE)]


def min_score(base, touched):
    return SENSITIVE_SCORE if base != "main" and touched else MIN_SCORE


def run_id(check):
    """The id of the Actions run a check run belongs to, 0 when it has none; a newer run has a higher one."""
    run = RUN.search(check.get("detailsUrl") or "")
    return int(run[1]) if run else 0


def superseded(check, rollup, succeeded):
    """Whether a cancelled check run was replaced: the same job of the same workflow succeeded on this head in a newer
    run, and after it was cancelled. Two events at once (a pull request opened, then edited) start two runs, the workflow's
    `concurrency` cancels the first, and the rollup keeps both. A job the newer run skipped counts too when that whole run
    succeeded (`succeeded`: the ids of the runs that did): alone, a skipped job holds nothing (`proven` beside a
    `Prove: N/A`, #1043). Only a cancelled run is ever left out: a failure holds whatever came after it."""
    run = run_id(check)
    if check.get("conclusion") != "CANCELLED" or not run:
        return False
    return any(c.get("__typename") == "CheckRun"
               and (c.get("conclusion") == "SUCCESS" or (c.get("conclusion") == "SKIPPED" and run_id(c) in succeeded))
               and (c.get("workflowName"), c.get("name")) == (check.get("workflowName"), check.get("name"))
               and run_id(c) > run and (c.get("completedAt") or "") >= (check.get("completedAt") or "~")
               for c in rollup)


def final_status(check):
    """Whether a check is a slow workflow's final-run status (FINAL_CONTEXT), which deferred() reads, not ci()."""
    return check.get("__typename") == "StatusContext" and (check.get("context") or "").startswith(FINAL_CONTEXT)


def deferred(rollup):
    """The slow workflows that deferred their jobs to the final run on this head: a final-run status still pending."""
    return sorted(c["context"].removeprefix(FINAL_CONTEXT) for c in rollup
                  if final_status(c) and c.get("state") in ("PENDING", "EXPECTED"))


def ci(rollup, succeeded=frozenset()):
    """("pass" | "fail" | "pending", failing check names); Greptile's own check is the score, not CI, and a final-run
    status is deferred()'s. `succeeded`: the ids of the head's workflow runs that succeeded as a whole (superseded())."""
    failing, pending, seen = [], False, False
    for c in rollup:
        name = c.get("name") or c.get("context") or ""
        if "greptile" in name.lower() or final_status(c):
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


def missing(rollup, base, title=""):
    """The checks a pull request into `base` needs that haven't passed yet ("workflow / job")."""
    done = passed(rollup)
    if base != "main":
        return ["Prove / prove"] if FIX.match(title) and ("Prove", "prove") not in done else []
    runs = [c for c in rollup if c.get("__typename") == "CheckRun"]
    shards = {(c.get("workflowName"), m[1]): int(m[2]) for c in runs if (m := SHARD.match(c.get("name") or ""))}
    names = [(w, [f"{j} · {i} of {shards[w, j]}" for i in range(1, shards[w, j] + 1)] if (w, j) in shards else [j])
             for w, j in RELEASE_CHECKS]
    return [f"{w} / {name}" for w, jobs in names for name in jobs if (w, name) not in done]


def proven(rollup, paths):
    """Whether CI saw the pull request's tests fail without its fix."""
    edits_it = any(fnmatch.fnmatchcase(p, g) for p in paths for g in PROVE_PATHS)
    return ("Prove", "proven") in passed(rollup) and not edits_it


def busy(s):
    """Whether a check or reviewer is still at work on the head: what a push would cut short (tools/push-guard.py)."""
    return bool(s["ci"] == "pending" or s["running"] or s["approved"] or s.get("reran") or (s["deferred"] and s["labeled"])
                or not s["greptile"]["current"] or (s["codex_pending"] and not s["waited_out"]))


def decide(s):
    """(ready, settled, final_due) from a gathered state. final_due: everything passes but the slow jobs the head
    deferred to its final run, not yet started (no FINAL_LABEL): the inner loop is done."""
    if s["head_moved"] or s["mergeable"] == "CONFLICTING" or s["title_problems"]:
        return False, True, False
    # Runs approved or rerun by this call haven't started yet, whatever the rollup says.
    if s["approved"] or s.get("reran"):
        return False, False, False
    # Labeled for its final run, the head waits for the runs that label starts.
    finished = (s["ci"] != "pending" and not s["running"] and not s["awaiting_approval"]
                and not (s["deferred"] and s["labeled"]))
    ci_done = finished and s["ci"] == "pass" and not s["missing"] and s["mergeable"] == "MERGEABLE"
    scored = s["greptile"]["current"]
    reviews_in = (scored and not s["codex_pending"]) or s["waited_out"]
    passes = (ci_done and reviews_in and scored and s["greptile"]["score"] >= s["min_score"] and not s["unhandled"]
              and (s["proven"] or not s["require_proven"]))
    settled = reviews_in and ((ci_done and scored) or (finished and s["ci"] == "fail"))
    return passes and not s["deferred"], settled, passes and bool(s["deferred"]) and not s["labeled"]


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
        return 6
    return 0 if s["ready"] else 1 if s["settled"] else 2


def state(pr, expected, require_proven=False, final=False):
    view = gh("pr", "view", str(pr), "--repo", REPO, "--json",
              "headRefOid,baseRefName,title,mergeable,statusCheckRollup,labels")
    head = view["headRefOid"]
    runs = gh("api", f"repos/{REPO}/actions/runs?head_sha={head}&per_page=100",
              "--jq", "[.workflow_runs[] | {id, name, status, conclusion, created_at, run_attempt}]") or []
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
    if checks == "pass" and not running and (unran := skipped_final(view["statusCheckRollup"], final_runs)):
        checks, failing = "fail", failing + unran
    pages = gh("api", "--paginate", "--slurp", f"repos/{REPO}/issues/{pr}/comments")
    comments = [c for page in pages for c in page]
    owner, name = REPO.split("/")
    threads = gh("api", "graphql", "--paginate", "--slurp", "-F", f"owner={owner}", "-F", f"name={name}",
                 "-F", f"number={pr}", "-f", f"query={THREADS}") or []
    # A release into main keeps MIN_SCORE whatever it touches (SENSITIVE), so its files aren't read.
    files = [] if view["baseRefName"] == "main" else [
        f for page in gh("api", "--paginate", "--slurp", f"repos/{REPO}/pulls/{pr}/files?per_page=100")
        for f in page]
    # A rename counts by its old path too: moving a sensitive file away is a change to it.
    paths = [p for f in files for p in (f["filename"], f.get("previous_filename")) if p]
    touched = sensitive(paths)
    s = {"pr": pr, "head": head, "head_moved": bool(expected) and head != expected, "mergeable": view["mergeable"],
         "ci": checks, "failing": failing, "failing_jobs": failing_jobs(view["statusCheckRollup"], failing), "infra_failing": infra_failing(view["statusCheckRollup"], failing),
         "earlier_failures": earlier_failures(runs, final_runs), "flaky": earlier_failures(runs, final_runs, flaky=True),
         "missing": missing(view["statusCheckRollup"], view["baseRefName"], view["title"]),
         "title_problems": title_problems(view["title"], view["baseRefName"]),
         "proven": proven(view["statusCheckRollup"], paths), "require_proven": require_proven,
         "running": running, "awaiting_approval": waiting, "approved": approved,
         "deferred": deferred(view["statusCheckRollup"]),
         "labeled": FINAL_LABEL in {label["name"] for label in view.get("labels") or []}, "reran": [],
         "greptile": greptile(comments, head), "codex_pending": codex_pending(comments),
         "waited_out": waited_out(runs, datetime.datetime.now(datetime.timezone.utc)),
         "sensitive": touched, "min_score": min_score(view["baseRefName"], touched),
         "unhandled": unhandled([t for page in threads
                                 for t in page["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]], comments)}
    judge(s)
    if final and s["final_due"]:
        start_final(pr)
        s["labeled"] = True
        judge(s)
    elif final and s["settled"] and s["ci"] == "fail":
        s["reran"] = rerun_final(view["statusCheckRollup"], failing, runs, final_runs)
        judge(s)
    return s


def activity(pr):
    """What busy() reads, and no more (three GitHub calls, where state() makes six or more): for the pre-push hook."""
    view = gh("pr", "view", str(pr), "--repo", REPO, "--json", "headRefOid,statusCheckRollup,labels")
    head = view["headRefOid"]
    runs = gh("api", f"repos/{REPO}/actions/runs?head_sha={head}&per_page=100",
              "--jq", "[.workflow_runs[] | {id, status, created_at}]") or []
    comments = [c for page in gh("api", "--paginate", "--slurp", f"repos/{REPO}/issues/{pr}/comments") for c in page]
    return {"pr": pr, "head": head, "ci": ci(view["statusCheckRollup"])[0], "approved": [],
            "running": [r["id"] for r in runs if r["status"] != "completed"], "missing": [], "mergeable": "MERGEABLE",
            "deferred": deferred(view["statusCheckRollup"]),
            "labeled": FINAL_LABEL in {label["name"] for label in view.get("labels") or []},
            "greptile": greptile(comments, head), "codex_pending": codex_pending(comments),
            "waited_out": waited_out(runs, datetime.datetime.now(datetime.timezone.utc))}


def start_final(pr):
    """Label the pull request FINAL_LABEL: the slow workflows' `labeled` run is its final run."""
    gh("api", "-X", "POST", f"repos/{REPO}/issues/{pr}/labels", "-f", f"labels[]={FINAL_LABEL}")


def ran_final(rollup):
    """The workflows whose final run ran on this head: their final-run status says success."""
    return {c["context"].removeprefix(FINAL_CONTEXT) for c in rollup if final_status(c) and c.get("state") == "SUCCESS"}


def skipped_final(rollup, final_runs):
    """The final run's failures that no job shows: a workflow whose final-run status says it ran, finished with no job
    of its own (beside the `final` job that decides) succeeded on this head. Its slow jobs were skipped, so the status
    alone proves nothing about them."""
    done = {c.get("workflowName") for c in rollup if c.get("__typename") == "CheckRun" and c.get("conclusion") == "SUCCESS"
            and not (c.get("name") or "").startswith("final")}
    return sorted(f"{FINAL_CONTEXT}{w} (no slow job ran)" for w in final_runs - done)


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


STATUS = {0: "ready", 1: "not_ready", 2: "waiting", 3: "error", 4: "head_moved", 5: "awaiting_approval", 6: "final_due"}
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
    out += ["release-checks"] if s["missing"] else []
    out += ["rerun"] if s.get("reran") else []
    out += ["final-run"] if s["deferred"] and s["labeled"] else []
    out += ["greptile"] if not s["greptile"]["current"] else []
    out += ["codex"] if s["codex_pending"] and not s["waited_out"] else []
    return ",".join(out + (["mergeable"] if s["mergeable"] == "UNKNOWN" else [])) or "reviews"


def holding(s):
    """Why a settled gate isn't ready."""
    g = s["greptile"]
    out = ["conflict"] if s["mergeable"] == "CONFLICTING" else []
    out += ["title"] if s["title_problems"] else []
    out += ["ci"] if s["ci"] == "fail" else []
    out += ["score"] if not g["current"] or g["score"] < s["min_score"] else []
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
        if code == 1:
            parts.append(f"why={holding(s)}")
        if s["failing"]:
            parts.append(f"failing={failing_field(s['failing'], s.get('logs', []))}")
        if code == 2:
            parts.append(f"waiting={waiting_on(s)}")
        if s["deferred"]:
            parts.append(f"deferred={quoted(','.join(s['deferred']))}")
    parts.append(f"details={details}")
    if code in (2, 3):
        parts.append(f"rerun={quoted(rerun)}")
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


def watch(pr, expected, require_proven, budget, events, rerun, out=sys.stdout, hold=0, final=False):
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
            s = state(pr, expected, require_proven, final)
        except subprocess.CalledProcessError as e:
            s = {"pr": pr, "error": (e.stderr or str(e)).strip()}
        code = exit_code(s)
        left = deadline - time.monotonic()
        if hold and code in (0, 1, 6) and not events.heard and left > 0:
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
            sys.exit(watch(a.pr, a.approve_ci, a.require_proven, budget, events, rerun, hold=a.hold, final=a.final))
        finally:
            events.stop()
    try:
        s = state(a.pr, a.approve_ci, a.require_proven, a.final)
    except subprocess.CalledProcessError as e:
        s = {"pr": a.pr, "error": (e.stderr or str(e)).strip()}
    print(json.dumps(s, indent=2))
    sys.exit(exit_code(s))


if __name__ == "__main__":
    main()
