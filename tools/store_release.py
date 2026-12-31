#!/usr/bin/env python3
"""What the App Store and Google Play submissions share: release notes and their length limits, the
release they compare with, and change detection. Each store's own rules stay in its script.

Imported by tools/asc-submit.py and tools/play-submit.py (run from tools/, so a plain import works).
Run by itself it checks the notes the checked-out version would ship with, before it is released:
too long for a store fails, on the release PR into main (.github/workflows/tool-tests.yml). PRS as
for the submissions; without it only the WhatsNew.md sections are checked.
`--bullets` prints the What's New bullets of the PRs (PRS) merged since the last release, what the
release branch writes its sections from. `--unwritten <base>` fails when the notes differ from the
ref's, except for unchanged notes brought back from the tagged main commit.
"""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Each phone app's notes file and its store's limit, in characters per language.
NOTES = {"iPhone": ROOT / "apps/ios/WhatsNew.md", "Android": ROOT / "apps/android/WhatsNew.md"}
LIMITS = {"iPhone": 4000, "Android": 500}

# For a release with neither a WhatsNew.md section nor PR bullets.
GENERIC_NOTES = {"en-US": "Bug fixes and improvements.", "zh-Hant": "錯誤修正與改進。"}


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, check=False).stdout.strip()


def release_base(shipped, tag):
    """The ref a release is compared with: the store's version's tag, else the tag before `tag`."""
    return f"v{shipped}" if shipped and git("tag", "-l", f"v{shipped}") else \
        git("describe", "--tags", "--abbrev=0", "--match", "v*", f"{tag}^")


def changed(base, tag, paths):
    """Whether anything under `paths` (git pathspecs) differs between two refs."""
    return bool(git("diff", "--name-only", base, tag, "--", *paths))


def locked_out(shipped, tag):
    """Whether the host at `tag` turns the store's app version away (its MIN_APP is newer), so the
    app ships even without changes of its own."""
    found = re.search(r'pub const MIN_APP: &str = "([^"]+)";', git("show", f"{tag}:host/src/compat.rs"))
    return bool(shipped and found) and tuple(map(int, found[1].split("."))) > tuple(map(int, shipped.split(".")))


def release_notes(path, version):
    """{locale: text} from the `## <version>` section of a WhatsNew.md, split by `### <locale>` headings."""
    text = path.read_text() if path.exists() else ""
    section = re.search(rf"^## {re.escape(version)}\s*$(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not section:
        return {}
    parts = re.split(r"^### +(\S+)\s*$", section.group(1), flags=re.M)[1:]
    return {loc: body.strip() for loc, body in zip(parts[::2], parts[1::2]) if body.strip()}


def pr_notes(prs, commits, platform):
    """{locale: bullets} from "### <locale>" under "## What's New: <platform>" in the PRs merged
    into this release."""
    notes = {}
    for pr in prs:
        if (pr.get("mergeCommit") or {}).get("oid") not in commits:
            continue
        body = re.sub(r"<!--.*?-->", "", (pr.get("body") or "").replace("\r\n", "\n"), flags=re.S)
        section = re.search(rf"^## What.s New: {platform}[ \t]*$(.*?)(?=^## |\Z)", body, flags=re.M | re.S)
        for loc, text in re.findall(r"^### +(\S+)[ \t]*$(.*?)(?=^### |\Z)", section[1] if section else "",
                                    flags=re.M | re.S):
            # Only filled bullets count: text after the section (a PR footer) is not a note.
            for line in map(str.strip, text.splitlines()):
                if re.match(r"[-*] +\S", line) and line not in notes.setdefault(loc, []):
                    notes[loc].append(line)
    return {loc: "\n".join(lines) for loc, lines in notes.items() if lines}


def notes_for(version, platform, base, tag):
    """({locale: text}, source): the version's section in `platform`'s WhatsNew.md, else the PRs' What's
    New bullets for it merged since `base` (PRS: `gh pr list --json body,mergeCommit` output), else none."""
    if notes := release_notes(NOTES[platform], version):
        return notes, NOTES[platform].name
    if os.environ.get("PRS"):
        with open(os.environ["PRS"]) as prs:
            commits = set(git("rev-list", f"{base}..{tag}" if base else tag).split())
            if notes := pr_notes(json.load(prs), commits, platform):
                return notes, "PRs"
    return {}, None


def fit(text, platform, locale):
    """`text` within the store's limit, cut at its last whole line. The release PR's check keeps notes
    from getting here too long; a cut is said out loud."""
    limit = LIMITS[platform]
    if len(text) <= limit:
        return text
    cut = text[:limit + 1].rpartition("\n")[0] or text[:limit]
    print(f"::warning::The {platform} {locale} notes have {len(text)} characters, {limit} at most: cut to {len(cut)}")
    return cut


def too_long(version, base, head):
    """An error for each platform and language whose notes for `version` its store wouldn't take whole."""
    errors = []
    for platform, limit in LIMITS.items():
        notes, source = notes_for(version, platform, base, head)
        path = NOTES[platform].relative_to(ROOT)
        fix = f"write a shorter `## {version}` section in {path}" if source == "PRs" else f"shorten it in {path}"
        for locale, text in notes.items():
            if (over := len(text) - limit) > 0:
                errors.append(f"{platform} {version} {locale} notes (from {source}): {len(text)} characters, {over} over "
                              f"the store's {limit}; {fix}: keep what users notice most, fold small fixes into one line, "
                              "and say the same in both languages")
    return errors


def bullets(prs, commits):
    """The PRs' bullets as one text, by platform and language."""
    return "\n\n".join(f"## {platform}\n### {locale}\n{text}" for platform in NOTES
                       for locale, text in pr_notes(prs, commits, platform).items())


def sections(text):
    """The versions' sections of a WhatsNew.md, without the comment above them."""
    return text[found.start():].strip() if (found := re.search(r"^## ", text, re.M)) else ""


def written(base):
    """The notes files whose sections differ from `base`'s."""
    paths = [path.relative_to(ROOT).as_posix() for path in NOTES.values()]
    edits = [path for path in paths if sections((ROOT / path).read_text()) != sections(git("show", f"{base}:{path}"))]
    # A conflict sends the release back through a PR. Both files must match the newly inherited release.
    main = "refs/remotes/origin/main"
    if edits and git("tag", "-l", "v[0-9]*", "--points-at", main, "--merged", "HEAD", "--no-merged", base):
        if subprocess.run(["git", "diff", "--quiet", main, "--", *paths], cwd=ROOT).returncode == 0:
            return []
    return edits


def main():
    if sys.argv[1:2] == ["--bullets"]:
        with open(os.environ["PRS"]) as prs:
            print(bullets(json.load(prs), set(git("rev-list", f"{release_base(None, 'HEAD')}..HEAD").split())))
        return
    if sys.argv[1:2] == ["--unwritten"]:
        if files := written(sys.argv[2]):
            sys.exit(f"::error::{' and '.join(files)}: take this pull request's notes out and write them as bullets under "
                     "What's New in its description; the release branch gathers them (docs/guides/development.md#store-notes)")
        return
    version = re.search(r'MARKETING_VERSION: "?([\d.]+)', (ROOT / "apps/project.yml").read_text())[1]
    if git("tag", "-l", f"v{version}"):
        print(f"{version} is already released: no notes to check")
        return
    # The stores' own versions need their keys: the last release stands in for them.
    if errors := too_long(version, release_base(None, "HEAD"), "HEAD"):
        sys.exit("\n".join(f"::error::{error}" for error in errors))
    print(f"the {version} notes fit both stores")


if __name__ == "__main__":
    main()
