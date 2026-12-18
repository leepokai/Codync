#!/usr/bin/env python3
"""Fails an outside pull request (its author isn't the repository's owner) that changes what runs while the project is
installed or built, its dependencies, CI, git hooks or what steers agents and reviewers: the paths
tools/pr-security-scan.py flags (STEERS_AGENTS, RUNS_CODE). Those changes are the easiest to hide in a diff and run
the moment a branch is built, so the author opens an issue and the maintainer makes them
(docs/guides/security-check.md#build-and-dependency-changes-from-outside).

A package.json is compared key by key: any change counts but one to a script npm doesn't run by itself or to words
about the package (METADATA), so a PR may still edit, say, the `test` script's list of folders.

Dependabot's pull requests (docs/guides/dependency-updates.md) change dependencies by design: theirs are checked for
STEERS_AGENTS paths only, which Dependabot never edits. It is GitHub's own app, opening branches in this repository
only (a fork can't author as it), and only people with write access can push onto them.

PR_NUMBER=<n> PR_AUTHOR=<login> PR_AUTHOR_TYPE=<User|Bot> GITHUB_REPOSITORY=<owner/repo> GH_TOKEN=<token> python3 tools/pr-outside-files.py

Everything comes from the GitHub API as data: the PR's code is never checked out or run. Exit 0: the maintainer's PR,
or nothing blocked. Exit 1: names each blocked file and asks for an issue instead. Exit 2: GitHub's answer was
incomplete (a file list cut short, a package.json that didn't load or parse), so nothing can be passed.
"""

import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys
import urllib.parse

sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("scan", pathlib.Path(__file__).with_name("pr-security-scan.py"))
scan = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(scan)

# Case-insensitive: macOS reads `.Githooks/` or `Package.JSON` as the real thing.
STEERS_AGENTS = re.compile(scan.STEERS_AGENTS.pattern, re.I)
RUNS_CODE = re.compile(scan.RUNS_CODE.pattern, re.I)
PACKAGE_JSON = re.compile(r"(^|/)package\.json$", re.I)
# npm runs these by itself: on install, pack and publish, and `pre<x>`/`post<x>` around any `npm run <x>`.
AUTO_SCRIPTS = {"install", "prepare", "prepublish", "prepublishOnly", "publish", "pack", "uninstall", "version",
                "dependencies"}
# Words about the package that npm and the build tools never act on. Every other key counts, known or not.
METADATA = {"description", "keywords", "author", "contributors", "maintainers", "homepage", "repository", "bugs",
            "license", "funding"}
# GitHub's Dependabot app: a login with brackets is one only an app can have, and its user type must be Bot too.
DEPENDABOT = "dependabot[bot]"
ISSUES = "https://github.com/{repo}/issues/new/choose"
GUIDE = "https://github.com/{repo}/blob/dev/CONTRIBUTING.md#build-and-dependency-changes"


class Incomplete(Exception):
    """GitHub's answer can't be trusted to be whole: the check fails closed."""


def outside(author, repo):
    return author.lower() != repo.split("/")[0].lower()


def dependabot(author, author_type):
    return author.lower() == DEPENDABOT and author_type == "Bot"


def shown(path):
    """A file name safe to print: a name is the author's text, and a line starting `::` is a workflow command."""
    return re.sub(r"[^\x20-\x7e]", "?", path)[:200]


def blocked_path(path):
    """True when the path is blocked whatever changed in it. A package.json is blocked whole only in a folder that is
    (tools/, .github/, packaging/, …); elsewhere its keys decide. A path is also tried as a folder: a symlink named
    `.cargo` or `.githooks` is the folder to whoever builds."""
    if PACKAGE_JSON.search(path):
        folder = path.rsplit("/", 1)[0] + "/" if "/" in path else ""
        return blocked(folder + "_")
    return blocked(path) or blocked(path + "/")


def blocked(path):
    return bool(STEERS_AGENTS.search(path) or RUNS_CODE.search(path))


def install_time(manifest):
    """A parsed package.json without the scripts npm only runs when asked: everything else installs, configures the
    tools or runs by itself."""
    if not isinstance(manifest, dict):
        raise Incomplete("a package.json isn't a JSON object")
    scripts = manifest.get("scripts") or {}
    if not isinstance(scripts, dict):
        raise Incomplete("a package.json's scripts aren't an object")
    auto = {name: value for name, value in scripts.items()
            if name in AUTO_SCRIPTS or name.startswith(("pre", "post"))}
    return {**manifest, "scripts": auto}


def package_changes(before, after):
    """The keys that count and differ between two package.json texts (None for a file that isn't there)."""
    try:
        old = install_time(json.loads(before)) if before is not None else None
        new = install_time(json.loads(after)) if after is not None else None
    except json.JSONDecodeError as e:
        raise Incomplete(f"a package.json doesn't parse: {e}") from e
    if old is None or new is None:
        return ["the whole file"]
    scripts = sorted({*old["scripts"], *new["scripts"]})
    changed = [f"scripts.{name}" for name in scripts if old["scripts"].get(name) != new["scripts"].get(name)]
    return changed + sorted(key for key in {*old, *new} - {"scripts"} - METADATA if old.get(key) != new.get(key))


def steering(files):
    """(path, why) for each change to what steers agents and reviewers: all a Dependabot pull request is checked for."""
    found = []
    for f in files:
        paths = [f["filename"], *([f["previous_filename"]] if f.get("previous_filename") else [])]
        hit = [p for p in paths if STEERS_AGENTS.search(p) or STEERS_AGENTS.search(p + "/")]
        if hit:
            found.append((hit[0], "steers agents or reviewers, which a dependency update never changes"))
    return found


def problems(files, read):
    """(path, why) for each blocked change in a PR's file list ({filename, status, previous_filename?}, as the API lists
    them). `read(path, side)` gives a package.json's text on the 'base' or 'head' side, or None when it isn't there."""
    found = []
    for f in files:
        paths = [f["filename"], *([f["previous_filename"]] if f.get("previous_filename") else [])]
        whole = [p for p in paths if blocked_path(p)]
        if whole:
            found.append((whole[0], "runs at install or build time, changes dependencies, CI or hooks, or steers agents"))
        elif len(paths) > 1 and any(PACKAGE_JSON.search(p) for p in paths):
            # A package.json moved, copied, or made from another file: where its dependencies and install scripts
            # apply changes, whatever its keys say.
            found.append((f["filename"], "moves or copies a package.json, or renames a file to or from one"))
        elif any(PACKAGE_JSON.search(p) for p in paths):
            before = read(f["filename"], "base") if f["status"] != "added" else None
            after = read(f["filename"], "head") if f["status"] != "removed" else None
            changed = package_changes(before, after)
            if changed:
                found.append((f["filename"], f"changes install-time scripts, dependencies or settings ({', '.join(changed)})"))
    return found


def report(found, repo):
    issues, guide = ISSUES.format(repo=repo), GUIDE.format(repo=repo)
    lines = [
        "Thanks for the pull request! Pull requests from outside the project can't change files that run while it is "
        "installed or built, its dependencies, CI, git hooks, or the instructions for AI agents and reviewers. "
        "These files are in this one:",
        *[f"- {shown(path)}: {why}" for path, why in found],
        f"Please take them out of this pull request and open an issue saying what you need ({issues}); the maintainer "
        f"will make that change. Why: {guide}",
    ]
    text = "\n".join(lines)
    print(text)
    # One annotation for the whole message, its line breaks escaped as workflow commands want.
    print("::error::" + text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A"))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as out:
            out.write(text + "\n")


def gh(*args):
    return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout


def fetch(repo, number):
    """The PR's files, and a reader of its package.json files on the merge-base and head sides."""
    pr = json.loads(gh("api", f"repos/{repo}/pulls/{number}"))
    pages = json.loads(gh("api", "--paginate", "--slurp", f"repos/{repo}/pulls/{number}/files?per_page=100"))
    files = [f for page in pages for f in page]
    # The API lists 3000 files at most: a longer PR can't be checked, so it fails.
    if len(files) < pr["changed_files"]:
        raise Incomplete(f"GitHub listed {len(files)} of the PR's {pr['changed_files']} files")
    # Against where the PR left dev, not dev's tip: a branch behind dev isn't undoing dev's newer changes.
    base = json.loads(gh("api", f"repos/{repo}/compare/{pr['base']['sha']}...{pr['head']['sha']}"))["merge_base_commit"]["sha"]
    refs = {"base": base, "head": pr["head"]["sha"]}

    def read(path, side):
        try:
            return gh("api", "-H", "Accept: application/vnd.github.raw", f"repos/{repo}/contents/{urllib.parse.quote(path)}?ref={refs[side]}")
        except subprocess.CalledProcessError as e:
            raise Incomplete(f"couldn't read {shown(path)} at {side}: {e.stderr.strip()[:200]}") from e

    return files, read


def main():
    repo, number, author = os.environ["GITHUB_REPOSITORY"], os.environ["PR_NUMBER"], os.environ["PR_AUTHOR"]
    if not outside(author, repo):
        print(f"{shown(author)} is the maintainer: nothing to check.")
        return 0
    bot = dependabot(author, os.environ.get("PR_AUTHOR_TYPE", ""))
    try:
        files, read = fetch(repo, number)
        found = steering(files) if bot else problems(files, read)
    except Incomplete as e:
        print(f"::error::Can't check this pull request's files: {e}. Rerun the check; a PR too large for GitHub to "
              "list goes in smaller pieces.")
        return 2
    if not found:
        print(f"Checked {len(files)} file(s) of Dependabot's: nothing that steers agents or reviewers." if bot
              else f"Checked {len(files)} file(s): nothing that runs at install or build time.")
        return 0
    report(found, repo)
    return 1


if __name__ == "__main__":
    sys.exit(main())
