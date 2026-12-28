#!/usr/bin/env python3
"""Checks a pull request: its title is a Conventional Commit subject (tools/commit-msg.mjs), its body's Validation section (.github/pull_request_template.md) is filled in, it commits no
screenshots or other images and videos outside the folders that hold them on purpose, a UI change shows a screenshot in
its body, and neither its body nor the lines its diff adds carry a secret.

PR_TITLE=<title> PR_BASE=<branch> PR_BODY=<body> [PR_NUMBER=<n> GITHUB_REPOSITORY=<owner/repo>] python3 tools/pr-validation.py

With PR_NUMBER the changed files come from the GitHub API (gh), never from checking out the PR's code.
Exit 0: nothing found. Exit 1: prints each problem (a secret by where it is and its kind, never its value).
"""

import json
import os
import pathlib
import re
import subprocess
import sys

TEMPLATE = pathlib.Path(__file__).resolve().parent.parent / ".github/pull_request_template.md"
COMMIT_MSG = pathlib.Path(__file__).resolve().parent / "commit-msg.mjs"
# The folders that hold images and videos on purpose, the same for the git hooks and the repository lint.
MEDIA_POLICY = json.loads(pathlib.Path(__file__).resolve().with_name("media-policy.json").read_text())
ITEM = r"^\s*[-*] \[([ xX])\] (.+)$"


def checklist(body):
    """The (box mark, text) of each item in `body`'s Validation section, or None without one."""
    body = re.sub(r"<!--.*?-->", "", body.replace("\r\n", "\n"), flags=re.S)
    section = re.search(r"^## Validation[ \t]*$(.*?)(?=^## |\Z)", body, re.M | re.S)
    return [(mark, text.strip()) for mark, text in re.findall(ITEM, section[1], re.M)] if section else None


def required():
    items = checklist(TEMPLATE.read_text())
    if items is None:
        sys.exit(f"::error::{TEMPLATE.name} has no `## Validation` section to check against.")
    return [text for _, text in items]


def checklist_problems(body):
    items = checklist(body)
    if items is None:
        return ["The `## Validation` section of the PR template is missing."]
    unticked = [text for mark, text in items if mark == " "]
    found = [f"Unticked: {text} (tick it, adding \"N/A: <why>\" when it doesn't apply)" for text in unticked]
    need = required()
    # Counted, not matched word for word: rewording an item in the template doesn't fail the PRs already open.
    if len(items) < len(need):
        missing = [item for item in need if not any(text.startswith(item) for _, text in items)]
        found.append(f"Missing: {'; '.join(missing) or 'an item'} (keep every checklist item of the template)")
    return found


MEDIA = re.compile(rf"\.({'|'.join(MEDIA_POLICY['extensions'])})$", re.I)
MEDIA_HOMES = re.compile("|".join(f"(?:{home['path']})" for home in MEDIA_POLICY["homes"]))
SECRETS = {
    "Codync MCP token": r"cdy_mcp_[0-9a-f]{16,}",
    "OpenAI/Anthropic key": r"\bsk-(?:proj-|ant-|svcacct-)?[A-Za-z0-9_-]{20,}",
    "Clerk secret key": r"\bsk_(?:live|test)_[A-Za-z0-9]{20,}",
    "GitHub token": r"\b(?:gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{22,})",
    "Slack token": r"\bxox[bp]-[0-9A-Za-z-]{10,}",
    "AWS access key": r"\bAKIA[0-9A-Z]{16}\b",
    # A PEM block's own line, or a JSON-escaped key with its body after it.
    "private key": r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?:\s*$|\\n[A-Za-z0-9+/]{40})",
}
# A line that carries a made-up secret on purpose (a test of this very check, a doc example) says so.
ALLOW = "secret-scan: allow"


def fake(token):
    """A placeholder rather than a key: few distinct characters (xxxx, 0000), no digits or letters, or AWS's example."""
    if token.startswith("-----BEGIN"):
        return False
    body = token.split("_", 2)[-1] if token.startswith("cdy_mcp_") else token
    return len(set(body)) < 8 or not re.search(r"\d", body) or not re.search(r"[A-Za-z]", body) or "EXAMPLE" in token


def secrets(line):
    """The kinds of secret on one line, masked and made-up ones left out."""
    if ALLOW in line:
        return []
    return [kind for kind, pattern in SECRETS.items()
            if any(not fake(m[0]) for m in re.finditer(pattern, line))]


def added_lines(patch):
    """(line number in the new file, text) of each line a unified diff patch adds."""
    number = 0
    for line in (patch or "").splitlines():
        if line.startswith("@@"):
            number = int(re.search(r"\+(\d+)", line)[1])
        elif line.startswith("+"):
            yield number, line[1:]
            number += 1
        elif line.startswith(" "):
            number += 1


def file_problems(files):
    """Problems in a PR's changed files, as the GitHub API lists them ({filename, status, patch})."""
    found = []
    for f in files:
        name = f["filename"]
        if f["status"] in ("added", "renamed", "copied") and MEDIA.search(name) and not MEDIA_HOMES.match(name):
            found.append(f"Committed image or video: {name}. Upload screenshots to the PR description instead "
                         "(`gh pr edit <n> --attach <file>`, or paste them in the editor); app and site assets go in "
                         "the folders tools/media-policy.json lists.")
        found += [f"Secret ({kind}) at {name}:{n}: remove it and revoke it (add \"{ALLOW}\" only to a made-up one)"
                  for n, line in added_lines(f.get("patch")) for kind in secrets(line)]
    return found


def unscanned(files):
    """Text files GitHub serves without a diff (too large: lockfiles, built bundles): a warning, so they get read by hand."""
    return [f["filename"] for f in files
            if f["status"] != "removed" and f.get("changes") and "patch" not in f and not MEDIA.search(f["filename"])]


# What a person sees in a client: the views, widgets and design code of each app, the terminal UI, and the site's pictures
# of the apps (AGENTS.md "Cross-platform UI changes"). The host client and tests are not.
UI_PATHS = re.compile(
    r"^(apps/ios/(App|Views|Widgets|Share|Resources)/|apps/ios/Kit/Sources/(CodyncUI/|CodyncKit/(Design|Resources)/)"
    r"|apps/android/(app|design)/src/main/|apps/desktop/src/renderer/(?!client/)|host/src/tui/"
    r"|web/app/components/|web/public/(screens|demo)/)"
)
NOT_UI = re.compile(r"(\.test\.[jt]sx?$|/Tests?/|/tests?/|(^|/|_)tests\.rs$)")
UI_ITEM = "UI change"
# A screenshot or recording in the body: markdown or HTML image/video, or a file GitHub stored for a paste or drag.
PICTURE = re.compile(
    r"!\[[^\]]*\]\(\S+|<(img|video)\b|github\.com/user-attachments/|(private-)?user-images\.githubusercontent\.com/"
    r"|https?://\S+\.(png|jpe?g|gif|webp|mp4|mov)\b",
    re.I,
)
# What doesn't show in the rendered description: comments, fenced code blocks and inline code. A backtick fence's
# opening line holds no other backtick (```x``` is inline code), and its closing fence stands on a line of its own.
UNSHOWN = re.compile(
    r"<!--.*?-->|^ {0,3}(`{3,}(?=[^`\n]*$)|~{3,}).*?\n {0,3}\1[`~]*[ \t]*$|`[^`\n]+`", re.S | re.M
)


def ui_files(files):
    return [f["filename"] for f in files if UI_PATHS.match(f["filename"]) and not NOT_UI.search(f["filename"])]


def screenshot_problems(body, files):
    """A PR that changes a client's UI and ticks the UI item without "N/A" must show it: an image or video in its body."""
    touched = ui_files(files)
    # Emphasis around the label (`**UI change**`) still names the item.
    item = next((text for mark, text in checklist(body) or []
                 if re.sub(r"[*_`]", "", text).startswith(UI_ITEM) and mark != " "), None)
    if not touched or item is None or "n/a" in item.lower():
        return []
    if PICTURE.search(UNSHOWN.sub("", body.replace("\r\n", "\n"))):
        return []
    more = f" and {len(touched) - 1} more" if len(touched) > 1 else ""
    return [f"UI change without a screenshot ({touched[0]}{more}): "
            "upload a screenshot or recording of each changed client to the PR description (`gh pr edit <n> --attach "
            "<file>`, or paste it), or write on the UI change item \"N/A: <why>\" when nothing visible changes, or "
            "\"Screenshot N/A: can't upload: <why>\" with other evidence when it can't be uploaded."]


def title_problems(title, base):
    """The commit rules the title breaks, from tools/commit-msg.mjs so they are written once. The title is data: env only."""
    out = subprocess.run(["node", str(COMMIT_MSG), "--title"], env={**os.environ, "PR_TITLE": title, "PR_BASE": base},
                         capture_output=True, text=True)
    lines = out.stdout.splitlines()
    if out.returncode and not lines:
        raise RuntimeError(f"tools/commit-msg.mjs failed: {out.stderr}")
    return [f"Pull request title: {line} Edit the title to fix it (a bug fix is `fix(scope): ...`)." for line in lines]


def body_secrets(body):
    return [f"Secret ({kind}) in the PR description, line {n}: mask it (at most a prefix like cdy_mcp_••••) and revoke it"
            for n, line in enumerate(body.splitlines(), 1) for kind in secrets(line)]


def changed_files(repo, number):
    pages = subprocess.run(["gh", "api", "--paginate", "--slurp", f"repos/{repo}/pulls/{number}/files"],
                           check=True, capture_output=True, text=True).stdout
    return [f for page in json.loads(pages) for f in page]


def main():
    body = os.environ.get("PR_BODY", "")
    found = title_problems(os.environ["PR_TITLE"], os.environ["PR_BASE"])
    found += checklist_problems(body) + body_secrets(body)
    files = changed_files(os.environ["GITHUB_REPOSITORY"], number) if (number := os.environ.get("PR_NUMBER")) else []
    found += file_problems(files) + screenshot_problems(body, files)
    notes = [f"Diff too large to scan for secrets: {name}. Check it by hand." for name in unscanned(files)]
    for level, line in [("warning", n) for n in notes] + [("error", line) for line in found]:
        # Escaped so a file name with a newline can't start a workflow command of its own.
        print(f"::{level}::" + line.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A"))
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
