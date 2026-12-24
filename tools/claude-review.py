#!/usr/bin/env python3
"""Posts the Claude review workflow's findings on its pull request (.github/workflows/claude-review.yml).

Env: REPO, NUMBER, HEAD (the event's commit), ACTION (the event's), LABELED ("true" when the pull request had the label
ready-to-merge), RUN_URL, JOB (how the review job ended), DUE ("now" when it was to review HEAD, "later" when the final
run is, else empty), REVIEWER (the account and model that reviewed), RESULT ({"findings": [{path, line, severity,
trigger, body}]}), FIRST ("true" when no earlier review of this pull request was posted), UNUSABLE (why no account could
review, when none could), GH_TOKEN.
The first review posts each P1, P2 and pre-existing bug as a review thread (tools/pr-gate.py holds the merge until it is
answered): on its line, else on its file, else on the change's first file; and at most NITS nits, listed in the review
that marks HEAD as reviewed (where the next run starts from), which holds no merge. A later review posts P1s only: each
review adding new findings below that kept a pull request from ever settling.
Last, the head's status FINAL says whether code on it still waits for the final run's review (settled()).
"""

import collections
import json
import os
import re
import subprocess
import time

# What marks a thread as this workflow's, and a review as covering a commit (the workflow reads it back).
THREAD = "<!-- claude-review -->"
REVIEWED = "<!-- claude-review sha={} -->"
# The status that holds tools/pr-gate.py while it is pending, as a deferred slow workflow's (its FINAL_CONTEXT), and the
# label that starts the final run (.github/workflows/final-run.yml).
FINAL = "final run: Claude review"
FINAL_LABEL = "ready-to-merge"
# The pull request is public: an answer that carries something shaped like a credential is never posted.
SECRET = re.compile(r"sk-ant-|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_")
# The badge of each severity posted as a thread, worst first (REVIEW.md says what each means), in the form
# tools/pr-gate.py reads off a thread's first bytes: P1 must end `Fixed in <sha>` or `False positive:`; a P2 needs a
# reply, the fix or why not, and a resolved thread. So does a pre-existing bug, which has the P2 badge too: its label
# tells a reader that it isn't this change's.
BADGE = "**<sub><sub>![{0} Badge](https://img.shields.io/badge/{0}-{1}?style=flat)</sub></sub>**  "
SEVERITY = {"P1": ("P1", "orange", ""), "P2": ("P2", "yellow", ""),
            "pre_existing": ("P2", "yellow", "Pre-existing, not caused by this change. ")}
RANK = (*SEVERITY, "nit")
NITS = 3


def gh(*args, body=None):
    out = subprocess.run(["gh", "api", *args, *(["--input", "-"] if body else [])], check=True, capture_output=True,
                         text=True, input=json.dumps(body) if body else None).stdout
    return json.loads(out) if out.strip() else None


def parse(result, first=True):
    """The findings to post, worst first, or SystemExit: a model that answered nothing readable reviewed nothing.
    A later review (`first` false) keeps P1s only, whatever the model was told."""
    if not result.strip():
        raise SystemExit("Claude returned no answer")
    if SECRET.search(result):
        raise SystemExit("the answer holds something shaped like a credential: nothing posted")
    kept = sorted(json.loads(result)["findings"], key=lambda f: RANK.index(f["severity"]))
    if not first:
        return [f for f in kept if f["severity"] == "P1"]
    nits = [f for f in kept if f["severity"] == "nit"]
    return [f for f in kept if f["severity"] != "nit"] + nits[:NITS]


def plain(value):
    """The model's text with no HTML comment opener, so it can't plant a marker the workflow reads back."""
    return str(value).replace("<!--", "&lt;!--")


def text(finding):
    """A thread's text: the badge first, where the gate reads the severity, then the marker and the finding."""
    level, color, label = SEVERITY[finding["severity"]]
    return f"{BADGE.format(level, color)}{THREAD}\n{label}{plain(finding['body'])}\n\nTrigger: {plain(finding['trigger'])}"


def summary(findings, head, reviewer, found, first):
    """The review that marks HEAD as reviewed: the mark first (the workflow reads the first one), the counts, the nits."""
    threads = [f for f in findings if f["severity"] != "nit"]
    nits = [f for f in findings if f["severity"] == "nit"]
    left = (found or 0) - len(findings)
    out = (f"{REVIEWED.format(head)}\nClaude ({reviewer or 'unknown account'}) reviewed `{head[:8]}`: "
           f"{len(threads)} finding(s) in threads")
    if threads:
        # By severity: a P2 and a pre-existing bug have the same badge.
        counts = collections.Counter(f["severity"].replace("_", "-") for f in threads)
        out += f" ({', '.join(f'{n} {severity}' for severity, n in counts.items())})"
    if nits:
        out += f", {len(nits)} nit(s) below"
    if left > 0:
        out += (f", {left} nit(s) past the limit left out" if first else
                f", {left} finding(s) other than P1 left out: after the first review only P1s are posted")
    out += "."
    if nits:
        out += ("\n\nNits, the first review's only (no reply needed, they hold no merge):\n"
                + "".join(f"\n- `{plain(f['path'])}:{f['line']}`: {plain(f['body'])} Trigger: {plain(f['trigger'])}"
                          for f in nits))
    return out


def places(finding, first):
    """Where to try to put a finding's thread, the most precise first."""
    body = text(finding)
    return [
        {"path": finding["path"], "line": finding["line"], "side": "RIGHT", "body": body},
        {"path": finding["path"], "subject_type": "file", "body": body},
        {"path": first, "subject_type": "file", "body": f"{body}\n\n(On `{finding['path']}:{finding['line']}`.)"},
    ]


def posted(api, pull, head):
    """The (path, body) of this workflow's threads first posted on HEAD: re-running a post job that failed partway must
    not post them again. `original_commit_id` stays where the thread began (`commit_id` moves with later pushes), so a
    bug that comes back in a later commit gets a thread of its own."""
    pages = api(f"{pull}/comments?per_page=100", "--paginate", "--slurp") or []
    return {(c["path"], c["body"]) for page in pages for c in page
            if THREAD in c["body"] and c["original_commit_id"] == head}


def post(findings, repo, number, head, api=gh, reviewer="", found=None, first_review=True):
    pull = f"repos/{repo}/pulls/{number}"
    threads = [f for f in findings if f["severity"] != "nit"]
    first = api(f"{pull}/files?per_page=1")[0]["filename"] if threads else None
    done = posted(api, pull, head) if threads else set()
    for finding in threads:
        # Its thread is where the first place that GitHub accepted put it: on the line, the file, or the first file.
        if any((place["path"], place["body"]) in done for place in places(finding, first)):
            continue
        *tries, last = places(finding, first)
        for place in tries:
            try:
                api(f"{pull}/comments", body={**place, "commit_id": head})
                break
            except subprocess.CalledProcessError:
                continue  # GitHub refuses a line or file the diff doesn't show: the next place is coarser.
        else:
            api(f"{pull}/comments", body={**last, "commit_id": head})
    api(f"{pull}/reviews", body={"commit_id": head, "event": "COMMENT",
                                 "body": summary(findings, head, reviewer, found, first_review)})


def unreviewed(repo, number, head, why, final, api=gh):
    """Says on the pull request that HEAD went unreviewed, without the reviewed mark, so the next review covers it too.
    The after-code-change workflow reads this review's first words and has the local reviewer read the change."""
    then = ("That holds no merge: the local reviewer reads the change instead "
            "(docs/guides/after-code-change/reviewers.md)." if final else
            "The review before the merge covers these commits too.")
    api(f"repos/{repo}/pulls/{number}/reviews", body={
        "commit_id": head, "event": "COMMENT", "body": f"Claude did not review `{head[:8]}`: {why}. {then}",
    })


def settled(final, due, job, reviewed):
    """The head's FINAL status after this run, (state, description), or None when the head needs none.
    The final run always ends green: a review that failed or found no usable token holds no merge, and what it found is
    held by its threads. Before it, code nobody reviewed is pending: a push's, or an opening review's that failed."""
    if reviewed:
        return "success", "Claude reviewed this head"
    if final:
        missed = due == "now" or job != "success"
        return "success", "Claude could not review: see its comment" if missed else "Nothing new for Claude to review"
    if due or job != "success":
        return "pending", f"Claude reviews this at the final run (label {FINAL_LABEL})"
    return None


def again(call):
    """`call`, tried three times in all: a status left pending on a final run, or a label left on a deferred head (the
    gate waits for a run no event will start), holds the merge until someone looks."""
    for pause in (5, 20, None):
        try:
            return call()
        except subprocess.CalledProcessError:
            if pause is None:
                raise
            time.sleep(pause)


def unlabel(repo, number, api=gh):
    """Takes FINAL_LABEL off; one that is off already (HTTP 404) is fine."""
    try:
        api(f"repos/{repo}/issues/{number}/labels/{FINAL_LABEL}", "-X", "DELETE")
    except subprocess.CalledProcessError as error:
        if "HTTP 404" not in (error.stderr or ""):
            raise


def main(env, api=gh):
    repo, number, head, action = env["REPO"], env["NUMBER"], env["HEAD"], env["ACTION"]
    due, job, unusable = env.get("DUE", ""), env["JOB"], env.get("UNUSABLE")
    final = action == "labeled"
    reviewed = False
    try:
        if due == "now" and job == "success" and not unusable:
            result = env.get("RESULT", "")
            # Unset counts as a later review: posting fewer findings is the safe side.
            first_review = env.get("FIRST") == "true"
            findings = parse(result, first_review)
            post(findings, repo, number, head, api, reviewer=env.get("REVIEWER", ""),
                 found=len(json.loads(result)["findings"]), first_review=first_review)
            reviewed = True
        elif due == "now" or (job != "success" and action != "synchronize"):
            why = f"no usable Claude token ({unusable})" if unusable else f"[its run]({env['RUN_URL']}) failed"
            unreviewed(repo, number, head, why, final, api)
        # A new head starts back in the inner loop. The slow workflows take the label off too, but not on a pull request
        # that touches none of their paths.
        if not final and env.get("LABELED") == "true":
            again(lambda: unlabel(repo, number, api))
    finally:
        # Also when posting failed: that job is red, which holds the merge by itself and can be run again.
        if status := settled(final, due, job, reviewed):
            state, description = status
            again(lambda: api(f"repos/{repo}/statuses/{head}", body={
                "state": state, "context": FINAL, "description": description, "target_url": env["RUN_URL"]}))


if __name__ == "__main__":
    main(os.environ)
