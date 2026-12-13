#!/usr/bin/env python3
"""Posts the Claude review workflow's findings on its pull request (.github/workflows/claude-review.yml).

Env: REPO, NUMBER, HEAD (the reviewed commit), REVIEWER (the account and model that reviewed), RESULT ({"findings": [{path, line, body}]}), GH_TOKEN.
Each finding becomes a review thread (tools/pr-gate.py holds the merge until it is answered): on its line, else on its
file, else on the change's first file. Then one review marks HEAD as reviewed, where the next run starts from.
"""

import json
import os
import re
import subprocess

# What marks a thread as this workflow's, and a review as covering a commit (the workflow reads it back).
THREAD = "<!-- claude-review -->"
REVIEWED = "<!-- claude-review sha={} -->"
# The pull request is public: an answer that carries something shaped like a credential is never posted.
SECRET = re.compile(r"sk-ant-|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_")


def gh(*args, body=None):
    out = subprocess.run(["gh", "api", *args, *(["--input", "-"] if body else [])], check=True, capture_output=True,
                         text=True, input=json.dumps(body) if body else None).stdout
    return json.loads(out) if out.strip() else None


def parse(result):
    """The findings, or SystemExit: a model that answered nothing readable reviewed nothing."""
    if not result.strip():
        raise SystemExit("Claude returned no answer")
    if SECRET.search(result):
        raise SystemExit("the answer holds something shaped like a credential: nothing posted")
    return json.loads(result)["findings"]


def places(finding, first):
    """Where to try to put a finding's thread, the most precise first."""
    body = f"{THREAD}\n{finding['body']}"
    return [
        {"path": finding["path"], "line": finding["line"], "side": "RIGHT", "body": body},
        {"path": finding["path"], "subject_type": "file", "body": body},
        {"path": first, "subject_type": "file",
         "body": f"{THREAD}\n`{finding['path']}:{finding['line']}`: {finding['body']}"},
    ]


def posted(api, pull, head):
    """The (path, body) of this workflow's threads first posted on HEAD: re-running a post job that failed partway must
    not post them again. `original_commit_id` stays where the thread began (`commit_id` moves with later pushes), so a
    bug that comes back in a later commit gets a thread of its own."""
    pages = api(f"{pull}/comments?per_page=100", "--paginate", "--slurp") or []
    return {(c["path"], c["body"]) for page in pages for c in page
            if c["body"].startswith(THREAD) and c["original_commit_id"] == head}


def post(findings, repo, number, head, api=gh, reviewer=""):
    pull = f"repos/{repo}/pulls/{number}"
    first = api(f"{pull}/files?per_page=1")[0]["filename"] if findings else None
    done = posted(api, pull, head) if findings else set()
    for finding in findings:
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
    api(f"{pull}/reviews", body={
        "commit_id": head, "event": "COMMENT",
        "body": f"{REVIEWED.format(head)}\nClaude ({reviewer or 'unknown account'}) reviewed `{head[:8]}`: {len(findings)} finding(s).",
    })


if __name__ == "__main__":
    post(parse(os.environ.get("RESULT", "")), os.environ["REPO"], os.environ["NUMBER"], os.environ["HEAD"],
         reviewer=os.environ.get("REVIEWER", ""))
