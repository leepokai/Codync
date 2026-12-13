"""Self-check for claude-review.py and the marker the workflow reads back: python3 tools/claude-review-test.py"""

import importlib.util
import json
import pathlib
import re
import subprocess
import sys

sys.dont_write_bytecode = True
here = pathlib.Path(__file__).parent
spec = importlib.util.spec_from_file_location("review", here / "claude-review.py")
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)

head = "a" * 40


def run(findings, refuse=(), existing=(), found=None):
    """Posts against a fake API that refuses the comments whose (path, has a line) is listed."""
    sent = []

    def api(url, *flags, body=None):
        if body is None and "/comments" in url:
            return [[{"path": path, "body": text, "original_commit_id": sha, "commit_id": head} for path, text, sha in existing]]
        if body is None:
            return [{"filename": "first.rs"}]
        if (body.get("path"), "line" in body) in refuse:
            raise subprocess.CalledProcessError(1, "gh")
        sent.append((url.rsplit("/", 1)[1], body))

    review.post(findings, "o/r", "7", head, api, "FFA, claude-mythos-5-2", found)
    return sent


finding = {"path": "a.rs", "line": 9, "severity": "P1", "trigger": "a restart mid-send", "body": "A restart loses the queue."}
(kind, comment), (last, summary) = run([finding])
assert kind == "comments" and comment["line"] == 9 and comment["commit_id"] == head
assert review.THREAD in comment["body"] and "a restart mid-send" in comment["body"]
# The badge's bold is closed: GitHub shows an unclosed `**` as two asterisks before the badge.
assert comment["body"].split(review.THREAD)[0].count("**") == 2
assert last == "reviews" and summary["event"] == "COMMENT" and f"sha={head}" in summary["body"] and "Claude (FFA, claude-mythos-5-2)" in summary["body"]
# A line the diff doesn't show goes on the file, a file it doesn't touch on the change's first file.
assert run([finding], {("a.rs", True)})[0][1]["subject_type"] == "file"
moved = run([finding], {("a.rs", True), ("a.rs", False)})[0][1]
assert moved["path"] == "first.rs" and "a.rs:9" in moved["body"]
# A thread already on this commit is not posted again (a re-run of a failed post job), wherever it landed; one on an
# older commit is, so a bug that comes back gets a thread of its own, and so is a finding elsewhere with the same text.
text = review.text(finding)
fallback = review.places(finding, "first.rs")[2]["body"]
posts = lambda existing: [k for k, _ in run([finding], existing=existing)]
assert posts([("a.rs", text, head)]) == ["reviews"]
assert posts([("first.rs", fallback, head)]) == ["reviews"]
assert posts([("a.rs", text, "b" * 40)]) == ["comments", "reviews"]
assert posts([("b.rs", text, head)]) == ["comments", "reviews"]
assert posts([("a.rs", finding["body"], head)]) == ["comments", "reviews"]
# The summary says how many nits were left out.
assert "1 finding(s), 2 nit(s) past the limit left out." in run([finding], found=3)[-1][1]["body"]
assert run([finding], found=1)[-1][1]["body"].endswith("1 finding(s).")
# No findings still marks the commit as reviewed.
assert [k for k, _ in run([])] == ["reviews"]

assert review.parse(json.dumps({"findings": [finding]})) == [finding]
# Ranked P1, pre-existing, nit, with at most NITS nits.
nit = {**finding, "severity": "nit"}
old = {**finding, "severity": "pre_existing"}
kept = review.parse(json.dumps({"findings": [nit, old, nit, nit, nit, finding]}))
assert [f["severity"] for f in kept] == ["P1", "pre_existing"] + ["nit"] * review.NITS
for bad in ("", json.dumps({"findings": [{**finding, "body": "sk-ant-oat01-x"}]})):
    try:
        review.parse(bad)
        raise AssertionError(f"posted {bad!r}")
    except SystemExit:
        pass

# The workflow finds the last reviewed commit by the marker the script writes.
workflow = (here.parent / ".github/workflows/claude-review.yml").read_text()
pattern = re.search(r'capture\("(.+?)"\)', workflow).group(1).replace("(?<sha>", "(?P<sha>")
assert re.search(pattern, review.REVIEWED.format(head)).group("sha") == head
# The JSON handed to Claude parses: a schema it can't read fails every review. The severities are the ones posted.
for key in ("FIND_SCHEMA", "REVIEW_SETTINGS"):
    json.loads(re.search(key + r": '(.+)'", workflow).group(1))
find_schema = json.loads(re.search(r"FIND_SCHEMA: '(.+)'", workflow).group(1))
assert set(find_schema["properties"]["findings"]["items"]["properties"]["severity"]["enum"]) == set(review.SEVERITY)
# Account FFA runs only Mythos and account PERSONAL only Fable, in that order, each on the one prompt and schema; the
# second only after the first failed or isn't set, a red job when neither reviewed, and the posted review names the one
# that did.
ffa = workflow.index("secrets.CLAUDE_CODE_OAUTH_TOKEN_FFA }}")
personal = workflow.index("secrets.CLAUDE_CODE_OAUTH_TOKEN_PERSONAL }}")
assert ffa < workflow.index("--model claude-mythos-5-2") < personal < workflow.index("--model fable")
assert "secrets.CLAUDE_CODE_OAUTH_TOKEN }}" not in workflow and "opus" not in workflow.lower()
assert workflow.count("${{ env.FIND_SCHEMA }}") == 2 and "steps.find_ffa.outcome != 'success' && env.HAS_PERSONAL == 'true'" in workflow
assert "steps.find_ffa.outcome != 'success' && steps.find_personal.outcome != 'success'" in workflow and "exit 1" in workflow
assert "steps.find_ffa.outcome == 'success' && 'FFA, claude-mythos-5-2' || 'PERSONAL, fable'" in workflow
# The tier comes from the base branch's plan, read before the checkout is changed.
plan = workflow.index('git show "$BASE:tools/after-code-change/plan.mjs"')
assert plan < workflow.index("find . -type l") < workflow.index("rm -rf .claude-review")
# The job outlasts every run stalling to its limit, so the step that says why nobody reviewed still runs.
job, *runs = (int(m) for m in re.findall(r"timeout-minutes: (\d+)", workflow)[:3])
assert job > sum(runs), (job, runs)
print("ok")
