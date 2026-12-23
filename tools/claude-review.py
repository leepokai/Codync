#!/usr/bin/env python3
"""Posts the Claude review workflow's findings on its pull request (.github/workflows/claude-review.yml).

Env: REPO, NUMBER, HEAD (the reviewed commit), REVIEWER (the account and model that reviewed), RESULT
({"findings": [{path, line, severity, trigger, body}]}), FIRST ("true" when no earlier review of this pull request was
posted), UNUSABLE (why no account could review, when none could), GH_TOKEN.
The first review posts each P1, P2 and pre-existing bug as a review thread (tools/pr-gate.py holds the merge until it is
answered): on its line, else on its file, else on the change's first file; and at most NITS nits, listed in the review
that marks HEAD as reviewed (where the next run starts from), which holds no merge. A later review posts P1s only: each
push's review adding new findings below that kept a pull request from ever settling.
"""

import collections
import json
import os
import re
import subprocess

# What marks a thread as this workflow's, and a review as covering a commit (the workflow reads it back).
THREAD = "<!-- claude-review -->"
REVIEWED = "<!-- claude-review sha={} -->"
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


def unreviewed(repo, number, head, why, api=gh):
    """Says on the pull request that HEAD went unreviewed, without the reviewed mark, so the next run reviews it too."""
    api(f"repos/{repo}/pulls/{number}/reviews", body={
        "commit_id": head, "event": "COMMENT",
        "body": f"Claude did not review `{head[:8]}`: no usable Claude token ({why}). The next push's review covers "
                "these commits too.",
    })


if __name__ == "__main__":
    if os.environ.get("UNUSABLE"):
        raise SystemExit(unreviewed(os.environ["REPO"], os.environ["NUMBER"], os.environ["HEAD"], os.environ["UNUSABLE"]))
    result = os.environ.get("RESULT", "")
    # Unset counts as a later review: posting fewer findings is the safe side.
    first_review = os.environ.get("FIRST") == "true"
    findings = parse(result, first_review)
    post(findings, os.environ["REPO"], os.environ["NUMBER"], os.environ["HEAD"], reviewer=os.environ.get("REVIEWER", ""),
         found=len(json.loads(result)["findings"]), first_review=first_review)
