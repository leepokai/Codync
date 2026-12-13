"""Self-check for claude-review.py and the marker the workflow reads back: python3 tools/claude-review-test.py"""

import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
here = pathlib.Path(__file__).parent
spec = importlib.util.spec_from_file_location("review", here / "claude-review.py")
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)

head = "a" * 40


def run(findings, refuse=(), existing=()):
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

    review.post(findings, "o/r", "7", head, api, "FFA, claude-mythos-5-2")
    return sent


finding = {"path": "a.rs", "line": 9, "body": "A restart loses the queue."}
(kind, comment), (last, summary) = run([finding])
assert kind == "comments" and comment["line"] == 9 and comment["commit_id"] == head
assert comment["body"].startswith(review.THREAD)
assert last == "reviews" and summary["event"] == "COMMENT" and f"sha={head}" in summary["body"] and "Claude (FFA, claude-mythos-5-2)" in summary["body"]
# A line the diff doesn't show goes on the file, a file it doesn't touch on the change's first file.
assert run([finding], {("a.rs", True)})[0][1]["subject_type"] == "file"
moved = run([finding], {("a.rs", True), ("a.rs", False)})[0][1]
assert moved["path"] == "first.rs" and "a.rs:9" in moved["body"]
# A thread already on this commit is not posted again (a re-run of a failed post job), wherever it landed; one on an
# older commit is, so a bug that comes back gets a thread of its own, and so is a finding elsewhere with the same text.
text = f"{review.THREAD}\n{finding['body']}"
fallback = f"{review.THREAD}\n`a.rs:9`: {finding['body']}"
posts = lambda existing: [k for k, _ in run([finding], existing=existing)]
assert posts([("a.rs", text, head)]) == ["reviews"]
assert posts([("first.rs", fallback, head)]) == ["reviews"]
assert posts([("a.rs", text, "b" * 40)]) == ["comments", "reviews"]
assert posts([("b.rs", text, head)]) == ["comments", "reviews"]
assert posts([("a.rs", finding["body"], head)]) == ["comments", "reviews"]
# No findings still marks the commit as reviewed.
assert [k for k, _ in run([])] == ["reviews"]

assert review.parse(json.dumps({"findings": [finding]})) == [finding]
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
# The JSON handed to Claude parses: a schema it can't read fails every review.
for key in ("REVIEW_SCHEMA", "REVIEW_SETTINGS"):
    json.loads(re.search(key + r": '(.+)'", workflow).group(1))
# Account FFA runs only Mythos and account PERSONAL only Fable, in that order, each on the one prompt and schema; the second only
# after the first failed or isn't set, a red job when neither reviewed, and the posted review names the one that did.
ffa = workflow.index("secrets.CLAUDE_CODE_OAUTH_TOKEN_FFA }}")
personal = workflow.index("secrets.CLAUDE_CODE_OAUTH_TOKEN_PERSONAL }}")
assert ffa < workflow.index("--model claude-mythos-5-2") < personal < workflow.index("--model fable")
# No usable account warns and stays green (tools/pr-gate.py holds no merge on it), and nothing is posted without an answer.
said = workflow[workflow.index("name: Say why no account reviewed"):workflow.index("\n  post:")]
assert "::warning::" in said and "exit 1" not in said and "::error::" not in said
assert "if: needs.review.outputs.head && needs.review.outputs.result" in workflow
assert "secrets.CLAUDE_CODE_OAUTH_TOKEN }}" not in workflow and "opus" not in workflow.lower()
# An account "answered" only when its step succeeded with a non-empty answer: one that succeeded with none falls through
# to the next account and, with no other answer, to the warning, instead of silently posting nothing.
ffa_answered = "(steps.ffa.outcome == 'success' && steps.ffa.outputs.structured_output)"
personal_answered = "(steps.personal.outcome == 'success' && steps.personal.outputs.structured_output)"
assert workflow.count("${{ env.REVIEW_SCHEMA }}") == 2 and f"!{ffa_answered} && env.HAS_PERSONAL == 'true'" in workflow
assert f"if: steps.diff.outputs.head && !{ffa_answered} && !{personal_answered}" in said and "succeeded with no answer" in said
assert f"result: ${{{{ {ffa_answered} || {personal_answered} || '' }}}}" in workflow
assert f"reviewer: ${{{{ {ffa_answered} && 'FFA, claude-mythos-5-2' || 'PERSONAL, fable' }}}}" in workflow
# The warning sends the maintainer to the token only when a step failed or a secret is unset, and to the run's log
# when a step succeeded with no answer (its token worked).
script = said[said.index("run: |") + len("run: |"):]
script = "\n".join(line.strip() for line in script.splitlines())
for ffa_said, personal_said, renew, log in [
    ("succeeded with no answer", "succeeded with no answer", False, True),
    ("failure", "secret CLAUDE_CODE_OAUTH_TOKEN_PERSONAL not set", True, False),
    ("succeeded with no answer", "cancelled", True, True),
]:
    with tempfile.NamedTemporaryFile("r") as summary:
        out = subprocess.run(["bash", "-c", script], capture_output=True, text=True, check=True, env={
            "FFA": ffa_said, "PERSONAL": personal_said, "GITHUB_STEP_SUMMARY": summary.name, "PATH": os.environ["PATH"]}).stdout
        assert out.startswith("::warning::No Claude review") and summary.read().strip() == out[len("::warning::"):].strip(), out
    assert ("Renew" in out) == renew and ("run's log" in out) == log and "merge isn't held" in out, out
# The job outlasts both accounts' runs stalling to their limits, so the step that says why nobody reviewed still runs.
job, *runs = (int(m) for m in re.findall(r"timeout-minutes: (\d+)", workflow)[:3])
assert job > sum(runs), (job, runs)
print("ok")
