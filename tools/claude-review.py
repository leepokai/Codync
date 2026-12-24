#!/usr/bin/env python3
"""Posts the Claude review workflow's findings on its pull request (.github/workflows/claude-review.yml).

Env: REPO, NUMBER, HEAD (the event's commit), RUN_URL, JOB (how the review job ended), REVIEWER (the account and model
that reviewed), RESULT ({"findings": [{path, line, severity, trigger, body}]}), UNUSABLE (why no account could review,
when none could), GH_TOKEN.
Each P1, P2 and pre-existing bug becomes a review thread (tools/pr-gate.py holds the merge until it is answered): on its
line, else on its file, else on the change's first file. At most NITS nits are listed in the review that marks HEAD as
reviewed, which holds no merge. That mark ends the pull request's reviews: Claude reviews it once.
A review that couldn't be made is said on the pull request instead (unreviewed()).
"""

import collections
import json
import os
import re
import subprocess

# What marks a thread as this workflow's, and a pull request as reviewed. The workflow's first step looks for REVIEWED's
# beginning and UNREVIEWED: a push to a pull request with either gets no review.
THREAD = "<!-- claude-review -->"
REVIEWED = "<!-- claude-review sha={} -->"
UNREVIEWED = "Claude did not review"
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


def parse(result):
    """The findings to post, worst first, or SystemExit: a model that answered nothing readable reviewed nothing."""
    if not result.strip():
        raise SystemExit("Claude returned no answer")
    if SECRET.search(result):
        raise SystemExit("the answer holds something shaped like a credential: nothing posted")
    kept = sorted(json.loads(result)["findings"], key=lambda f: RANK.index(f["severity"]))
    nits = [f for f in kept if f["severity"] == "nit"]
    return [f for f in kept if f["severity"] != "nit"] + nits[:NITS]


def plain(value):
    """The model's text with no HTML comment opener, so it can't plant a marker the workflow reads back."""
    return str(value).replace("<!--", "&lt;!--")


def text(finding):
    """A thread's text: the badge first, where the gate reads the severity, then the marker and the finding."""
    level, color, label = SEVERITY[finding["severity"]]
    return f"{BADGE.format(level, color)}{THREAD}\n{label}{plain(finding['body'])}\n\nTrigger: {plain(finding['trigger'])}"


def summary(findings, head, reviewer, found):
    """The review that marks HEAD as reviewed: the mark, the counts, the nits."""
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
        out += f", {left} nit(s) past the limit left out"
    out += "."
    if nits:
        out += ("\n\nNits (no reply needed, they hold no merge):\n"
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
    not post them again. `original_commit_id` stays where the thread began (`commit_id` moves with later pushes)."""
    pages = api(f"{pull}/comments?per_page=100", "--paginate", "--slurp") or []
    return {(c["path"], c["body"]) for page in pages for c in page
            if THREAD in c["body"] and c["original_commit_id"] == head}


def post(findings, repo, number, head, api=gh, reviewer="", found=None):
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
                                 "body": summary(findings, head, reviewer, found)})


def unreviewed(repo, number, head, why, api=gh):
    """Says on the pull request that Claude's one review couldn't be made. The after-code-change workflow reads the
    first words and has the local reviewer read the change."""
    api(f"repos/{repo}/pulls/{number}/reviews", body={
        "commit_id": head, "event": "COMMENT",
        "body": f"{UNREVIEWED} `{head[:8]}`: {why}. That holds no merge: the local reviewer reads the change instead "
                "(docs/guides/after-code-change/reviewers.md).",
    })


def main(env, api=gh):
    repo, number, head, unusable = env["REPO"], env["NUMBER"], env["HEAD"], env.get("UNUSABLE")
    if unusable or env["JOB"] != "success":
        why = f"no usable Claude token ({unusable})" if unusable else f"[its run]({env['RUN_URL']}) failed"
        return unreviewed(repo, number, head, why, api)
    result = env.get("RESULT", "")
    findings = parse(result)
    post(findings, repo, number, head, api, reviewer=env.get("REVIEWER", ""),
         found=len(json.loads(result)["findings"]))


if __name__ == "__main__":
    main(os.environ)
