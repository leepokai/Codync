#!/usr/bin/env python3
"""Checks a pull request: its body's Validation section (.github/pull_request_template.md) is filled in, it commits no
screenshots or other images and videos outside the folders that hold them on purpose, and neither its body nor the lines
its diff adds carry a secret.

PR_BODY=<body> [PR_NUMBER=<n> GITHUB_REPOSITORY=<owner/repo>] python3 tools/pr-validation.py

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


DEPLOYMENT = [re.compile(r) for r in json.loads(pathlib.Path(__file__).with_name("deployment-files.json").read_text())]


def deployment_problems(body, files):
    """A PR that changes a deployment file (tools/deployment-files.json) must say the maintainer approved it: its
    "Deployment files" item ticked without "N/A". Whoever can push can tick a box, so this marks the approval for the
    reader and the log; the approval itself is the maintainer's word (after-code-change stops for it)."""
    touched = [f["filename"] for f in files if any(r.search(f["filename"]) for r in DEPLOYMENT)]
    if not touched:
        return []
    item = next(((m, t) for m, t in checklist(body) or [] if t.startswith("Deployment files")), None)
    if item and item[0] != " " and "N/A" not in item[1]:
        return []
    return [f"Deployment files changed ({', '.join(touched[:5])}): tick the \"Deployment files\" item without N/A once the maintainer approved"]


MEDIA = re.compile(r"\.(png|jpe?g|gif|webp|mp4|mov)$", re.I)
# The folders that hold images and videos on purpose: the site, store art, docs figures, app and crate assets.
MEDIA_HOMES = re.compile(
    r"^(web/(public|app)/|marketing/|docs/(images|design)/|host/crates/[^/]+/assets/|apps/android/.+/res/"
    r"|apps/.+/(resources|Resources|assets)/|.+\.xcassets/)"
)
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
            found.append(f"Committed image or video: {name}. Paste screenshots into the PR description instead "
                         "(Ctrl+V or drag them into the editor); app and site assets go in their asset folders.")
        found += [f"Secret ({kind}) at {name}:{n}: remove it and revoke it (add \"{ALLOW}\" only to a made-up one)"
                  for n, line in added_lines(f.get("patch")) for kind in secrets(line)]
    return found


def unscanned(files):
    """Text files GitHub serves without a diff (too large: lockfiles, built bundles): a warning, so they get read by hand."""
    return [f["filename"] for f in files
            if f["status"] != "removed" and f.get("changes") and "patch" not in f and not MEDIA.search(f["filename"])]


def body_secrets(body):
    return [f"Secret ({kind}) in the PR description, line {n}: mask it (at most a prefix like cdy_mcp_••••) and revoke it"
            for n, line in enumerate(body.splitlines(), 1) for kind in secrets(line)]


def changed_files(repo, number):
    pages = subprocess.run(["gh", "api", "--paginate", "--slurp", f"repos/{repo}/pulls/{number}/files"],
                           check=True, capture_output=True, text=True).stdout
    return [f for page in json.loads(pages) for f in page]


def main():
    body = os.environ.get("PR_BODY", "")
    found = checklist_problems(body) + body_secrets(body)
    files = changed_files(os.environ["GITHUB_REPOSITORY"], number) if (number := os.environ.get("PR_NUMBER")) else []
    found += file_problems(files) + deployment_problems(body, files)
    notes = [f"Diff too large to scan for secrets: {name}. Check it by hand." for name in unscanned(files)]
    for level, line in [("warning", n) for n in notes] + [("error", line) for line in found]:
        # Escaped so a file name with a newline can't start a workflow command of its own.
        print(f"::{level}::" + line.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A"))
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
