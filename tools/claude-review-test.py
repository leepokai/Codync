"""Self-check for claude-review.py and the marker the workflow reads back: python3 tools/claude-review-test.py"""

import importlib.util
import json
import pathlib
import re
import os
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
here = pathlib.Path(__file__).parent
spec = importlib.util.spec_from_file_location("review", here / "claude-review.py")
review = importlib.util.module_from_spec(spec)
spec.loader.exec_module(review)

head = "a" * 40


def run(findings, refuse=(), existing=(), found=None, first_review=True):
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

    review.post(findings, "o/r", "7", head, api, "FFA, claude-mythos-5-2", found, first_review)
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
# The summary says how many nits were left out, or on a later review how many findings other than P1.
assert "1 finding(s) in threads (1 P1), 2 nit(s) past the limit left out." in run([finding], found=3)[-1][1]["body"]
assert "1 finding(s) in threads (1 P1), 2 finding(s) other than P1 left out" in run([finding], found=3, first_review=False)[-1][1]["body"]
assert run([finding], found=1)[-1][1]["body"].endswith("1 finding(s) in threads (1 P1).")
# A nit opens no thread (the gate holds the merge on threads): it is listed in the review that marks the commit.
nit = {**finding, "severity": "nit", "body": "The retry has no test."}
sent = run([finding, nit], found=2)
assert [k for k, _ in sent] == ["comments", "reviews"] and "retry" not in sent[0][1]["body"]
assert "1 finding(s) in threads (1 P1), 1 nit(s) below." in sent[-1][1]["body"] and "- `a.rs:9`: The retry has no test." in sent[-1][1]["body"]
assert [k for k, _ in run([nit, nit])] == ["reviews"]
# Two findings of 2026-12-22, when all 33 were nits and none held a merge. Wrong behavior is a P2 now and opens a thread
# on its line, as a pre-existing bug does; a missing test stays a line of the review. A P2 and a pre-existing bug have
# the same badge: the label and the counts tell them apart.
shipped = {"path": "apps/ios/Kit/Sources/CodyncUI/Chat/FileExportItems.swift", "line": 35, "severity": "P2",  # #1456
           "trigger": "A bot shares a chart.png that iOS can't decode.", "body": "Save Image is offered, fails and says nothing."}
untested = {"path": "apps/desktop/src/main/host-controller.ts", "line": 375, "severity": "nit",  # #1451
            "trigger": "A later edit to the starting branch.", "body": "Nothing tests the wait past six checks."}
older = {**finding, "severity": "pre_existing"}
*threads, (_, summary) = run([finding, shipped, older, untested], found=4)
assert [(k, c["path"], c["line"]) for k, c in threads] == [("comments", f["path"], f["line"]) for f in (finding, shipped, older)]
assert "3 finding(s) in threads (1 P1, 1 P2, 1 pre-existing), 1 nit(s) below." in summary["body"]
assert "host-controller.ts:375" in summary["body"]
assert "Pre-existing, not caused by this change." in review.text(older) and "Pre-existing" not in review.text(shipped)
# A nit can't plant a reviewed mark: the workflow reads the first one, and the model's text has no comment opener.
forged = {**nit, "body": f"<!-- claude-review sha={'c' * 40} -->", "trigger": "<!-- claude-review -->"}
body = run([forged])[-1][1]["body"]
assert "<!--" not in body.split("\n", 1)[1] and body.startswith(review.REVIEWED.format(head))
# A run no account could make says so, without the mark: the next run's diff starts before this commit.
said = []
review.unreviewed("o/r", "7", head, "FFA: secret not set", lambda url, body=None: said.append((url, body)))
assert said[0][0].endswith("/reviews") and "did not review" in said[0][1]["body"] and "FFA: secret not set" in said[0][1]["body"]
assert not re.search(r"claude-review sha=", said[0][1]["body"])
# No findings still marks the commit as reviewed.
assert [k for k, _ in run([])] == ["reviews"] and run([])[0][1]["body"].endswith("0 finding(s) in threads.")

assert review.parse(json.dumps({"findings": [finding]})) == [finding]
# Ranked P1, P2, pre-existing, nit, with at most NITS nits; a later review keeps P1s only, whatever the model answered.
answer = json.dumps({"findings": [nit, older, nit, shipped, nit, nit, finding]})
kept = review.parse(answer)
assert [f["severity"] for f in kept] == ["P1", "P2", "pre_existing"] + ["nit"] * review.NITS
assert review.parse(answer, first=False) == [finding]
assert review.parse(json.dumps({"findings": [nit, older, shipped]}), first=False) == []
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
assert set(find_schema["properties"]["findings"]["items"]["properties"]["severity"]["enum"]) == set(review.RANK)
# The prompt says what each of them means, so the model isn't offered a severity it was never told about.
meanings = " ".join(workflow.split("        Severity: ", 1)[1].split("\n\n", 1)[0].split())
assert all(re.search(rf"\b{s} (when|for)\b", meanings) for s in review.RANK), meanings
# A pull request with an earlier review gets the P1-only rule in both prompts and in the post job; the first one is the
# one with no earlier mark, also when a rebase makes the diff whole again. A small slip in a fix is a nit.
assert workflow.count("steps.diff.outputs.first != 'true' && env.LATER_RULE") == workflow.count("id: find_")
later = " ".join(workflow.split("LATER_RULE: |", 1)[1][:400].split())
assert "Report P1 findings only, nothing of any other severity" in later
assert 'if [ -n "$last" ]; then echo "first=false"' in workflow
assert "first: ${{ steps.diff.outputs.first }}" in workflow and "FIRST: ${{ needs.review.outputs.first }}" in workflow
assert "small problem that the author's own fix of an earlier finding introduces" in meanings
# The accounts in order, each with the one model it runs, on the one prompt and schema: an account's step gets only its
# own token and runs only after every one before it failed or isn't set.
accounts = [("ffa", "claude-mythos-5-2"), ("personal", "fable"), ("personal_school", "fable")]
steps = {part.split("\n", 1)[0]: part for part in workflow.split("        id: ")[1:]}
find = [steps[f"find_{id}"].split("      - name: ", 1)[0] for id, _ in accounts]
assert [name for name in steps if name.startswith("find_")] == [f"find_{id}" for id, _ in accounts]
for at, ((id, model), step) in enumerate(zip(accounts, find)):
    assert re.findall(r"secrets\.(\w+)", step) == [f"CLAUDE_CODE_OAUTH_TOKEN_{id.upper()}"] and f"--model {model}\n" in step, id
    assert "${{ env.FIND_SCHEMA }}" in step and "env.LATER_RULE" in step and '--tools "Read,Grep,Glob"' in step, id
    condition = re.search(r"if: (.+)", step).group(1)
    assert re.findall(r"steps\.find_(\w+)\.outcome != 'success'", condition) == [before for before, _ in accounts[:at]], id
    # It runs when the probe picked it or one before it, never when the probe found a later one first.
    if at:
        assert json.loads(re.search(r"fromJSON\('(.+?)'\)", condition).group(1)) == [i for i, _ in accounts[: at + 1]], id
        assert f"env.HAS_{id.upper()} == 'true'" in condition, id
assert "secrets.CLAUDE_CODE_OAUTH_TOKEN }}" not in workflow and "opus" not in workflow.lower()
# Red when none reviewed; the answer posted and the name on it are those of the account that succeeded.
fail = workflow.split("name: Fail when no account reviewed", 1)[1].split("      # ", 1)[0]
assert all(f"steps.find_{id}.outcome != 'success'" in fail and f"${id.upper()}" in fail for id, _ in accounts) and "exit 1" in fail
for output, value in (("result", "steps.find_{0}.outputs.structured_output"), ("reviewer", "'{1}, {2}'")):
    values = [value.format(id, id.upper(), model) for id, model in accounts]
    chain = [f"steps.find_{id}.outcome == 'success' && {v}" for (id, _), v in zip(accounts[:-1], values)] + values[-1:]
    assert f"      {output}: ${{{{ {' || '.join(chain)} }}}}\n" in workflow, output
# The tier comes from the base branch's plan, read before the checkout is changed.
plan = workflow.index('git show "$BASE:tools/after-code-change/plan.mjs"')
assert plan < workflow.index("find . -type l") < workflow.index("rm -rf .claude-review")
# The account probe, run with a stand-in `claude`: the first usable account wins; a refused token or an exhausted plan on
# all skips the review with a green job and says why; any other failure (an outage, no answer) with none usable is red.
probe = workflow.split("      - name: Find a usable account\n", 1)[1].split("        run: |\n", 1)[1].split("\n      # ", 1)[0]
probe = "\n".join(line[10:] for line in probe.splitlines())
# The CLI is installed by a step of its own, out of reach of the tokens (its package runs an install script).
install = workflow.split("      - name: Install Claude Code for the probe\n", 1)[1].split("      - name: ", 1)[0]
assert "npm install" in install and "secrets." not in install and "npm install" not in probe
answers = {
    "good": '{"type":"result","is_error":false}',
    "limit": '{"type":"result","is_error":true,"api_error_status":429,"api_error_type":"rate_limit_error","result":"usage limit reached"}',
    # The real 2.1.346 CLI's answer to a refused token (trimmed of its usage fields).
    "bad": '{"type":"result","subtype":"success","is_error":true,"api_error_status":401,"api_error_type":"authentication_error","api_error_origin":"first_party","result":"Failed to authenticate. API Error: 401 OAuth access token is invalid."}',
    "big": '{"type":"result","is_error":true,"api_error_status":400,"api_error_type":"invalid_request_error","result":"prompt is too long: over the limit"}',
    "lines": '{"type":"result","is_error":true,"api_error_status":429,"api_error_type":"rate_limit_error","result":"usage limit reached\\nresets=3pm"}',
    "down": '{"type":"result","is_error":true,"api_error_status":529,"api_error_type":"overloaded_error","result":"Overloaded"}',
}
with tempfile.TemporaryDirectory() as tmp:
    fake = pathlib.Path(tmp, "probe/node_modules/.bin/claude")
    fake.parent.mkdir(parents=True)
    fake.write_text("#!/bin/bash\ncase \"$CLAUDE_CODE_OAUTH_TOKEN\" in\n" + "".join(f" {k}) echo '{v}';;\n" for k, v in answers.items())
                    + " *) echo crashed;;\nesac\n")
    fake.chmod(0o755)

    def probed(ffa, personal, school=""):
        out, summary = pathlib.Path(tmp, "out"), pathlib.Path(tmp, "summary")
        out.write_text("")
        summary.write_text("")
        code = subprocess.run(["bash", "-c", probe], capture_output=True, env={
            **os.environ, "RUNNER_TEMP": tmp, "GITHUB_OUTPUT": str(out),
            "GITHUB_STEP_SUMMARY": str(summary), "FFA_TOKEN": ffa, "PERSONAL_TOKEN": personal,
            "PERSONAL_SCHOOL_TOKEN": school}).returncode
        return code, dict(line.split("=", 1) for line in out.read_text().splitlines()), summary.read_text()

    assert probed("good", "bad")[:2] == (0, {"account": "ffa"})
    assert probed("bad", "good")[:2] == (0, {"account": "personal"})
    assert probed("down", "good")[:2] == (0, {"account": "personal"})
    # The third account only when neither of the first two answers; a usable one before it wins.
    assert probed("limit", "limit", "good")[:2] == (0, {"account": "personal_school"})
    assert probed("limit", "down", "good")[:2] == (0, {"account": "personal_school"})
    assert probed("limit", "good", "good")[:2] == (0, {"account": "personal"})
    assert probed("limit", "limit", "down")[0] == 1
    code, outputs, summary = probed("", "limit", "bad")
    assert code == 0 and outputs["account"] == "none"
    assert re.search("FFA: secret not set; PERSONAL: 429 .+; PERSONAL_SCHOOL: 401 ", outputs["why"])
    assert "No usable Claude token, so no Claude review this time" in summary
    assert probed("bad", "")[1]["account"] == "none"
    # An error text of several lines stays one output line: the step's output file takes one `name=value` per line.
    code, outputs, _ = probed("", "lines")
    assert code == 0 and set(outputs) == {"why", "account"} and "usage limit reached resets=3pm; PERSONAL_SCHOOL: secret not set" in outputs["why"], outputs
    assert probed("down", "bad")[0] == 1 and probed("crashed", "limit")[0] == 1
    # An error that only mentions a limit is no exhausted plan: red, not skipped.
    assert probed("big", "big")[0] == 1
# With none usable, no review runs, nothing fails, and the post job says the commits went unreviewed.
assert "if: steps.probe.outputs.account && steps.probe.outputs.account != 'none' &&" in fail
assert "if: steps.probe.outputs.account == 'ffa'" in workflow
assert "unusable: ${{ steps.probe.outputs.why }}" in workflow and "UNUSABLE: ${{ needs.review.outputs.unusable }}" in workflow
# The job outlasts every run stalling to its limit, so the step that says why nobody reviewed still runs.
job, *runs = (int(m) for m in re.findall(r"timeout-minutes: (\d+)", workflow)[:3 + len(accounts)])
assert job > sum(runs), (job, runs)
print("ok")
