#!/usr/bin/env python3
"""Check the pins Dependabot can't read: the Swift packages of apps/project.yml (XcodeGen) and the command-line tools we
download by version (TOOLS).

    tools/check-pins.py            agreement (fails) + newer stable releases on GitHub (warns)
    tools/check-pins.py --offline  agreement only
    tools/check-pins.py --offline --staged  agreement of the staged files (the pre-commit hook)

Agreement: a package URL pinned in more than one place (apps/project.yml, every tracked Package.swift) has the same
requirement everywhere, and the Xcode project's tracked Package.resolved holds every package the project resolves
(its remote packages and those of its local ones), at each exact pin's version. Every package plugin we reviewed
(tools/swift-plugins.json) was reviewed at the commit Package.resolved holds. A mismatch exits 1, and so does a tool
whose version isn't where TOOLS says. Newer releases: for each remote package in apps/project.yml and each tool, the
highest non-draft, non-prerelease release on GitHub, once it is COOLDOWN_DAYS old (as Dependabot's cooldown,
docs/guides/dependency-updates.md). A newer one is a warning; a network or API error, or no GITHUB_TOKEN (or GH_TOKEN)
to ask with, is a warning too, never a failure.
"""

import argparse
import datetime
import http.client
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROJECT = "apps/project.yml"
RESOLVED = "apps/Codync.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved"
PLUGINS = "tools/swift-plugins.json"
PLUGIN_KEYS = ("packageIdentity", "targetName", "version", "fingerprint", "review")
PLUGIN_GUIDE = "docs/guides/dependency-updates.md#package-plugins"
COOLDOWN_DAYS = 7
FIX = ("give it the same version everywhere, then run `xcodegen generate --spec apps/project.yml` and resolve "
       "the packages again (docs/guides/dependency-updates.md#swift-packages-in-appsprojectyml)")
RESOLVE = ("resolve the packages again (`xcodebuild -resolvePackageDependencies -project apps/Codync.xcodeproj`) "
           "and commit it (docs/guides/dependency-updates.md#swift-packages-in-appsprojectyml)")
VERSION = re.compile(r"v?(\d+)\.(\d+)\.(\d+)")
GITHUB = re.compile(r"https://github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?/?")
# XcodeGen's requirement keys, as the kind Package.swift spells the same requirement with.
YAML_COMMENT = re.compile(r"\s+#.*$")
YAML_KINDS = {"exactVersion": "exact", "version": "exact", "from": "from", "majorVersion": "from",
              "minorVersion": "upToNextMinor", "branch": "branch", "revision": "revision"}
SWIFT_REQUIREMENT = re.compile(
    r'(?:(exact|from|branch|revision):\s*"([^"]+)"'
    r'|\.(exact|upToNextMajor|upToNextMinor|branch|revision)\((?:from:\s*)?"([^"]+)"\)'
    r'|"([^"]+)"\s*(\.\.<|\.\.\.)\s*"([^"]+)")')
SWIFT_PACKAGE = re.compile(r'\.package\(\s*(?:name:\s*"[^"]*",\s*)?url:\s*"([^"]+)",\s*([^)]*\)?)')


UPGRADE_PACKAGE = ("upgrade every pin of it to that version "
                   "(docs/guides/dependency-updates.md#swift-packages-in-appsprojectyml)")
UPGRADE_TOOL = ("upgrade its version there, with its checksum when it has one "
                "(docs/guides/dependency-updates/tools.md#command-line-tools-we-download)")


@dataclass(frozen=True)
class Pin:
    url: str
    requirement: str  # "exact 153.0.0", "from 1.0.0", "range 1.0.0..<2.0.0", ...
    file: str
    line: int
    tag: str = ""  # what a release's tag has before its version: "cli-" for cli-2.14.0
    upgrade: str = UPGRADE_PACKAGE

    @property
    def key(self):
        return normalize(self.url)

    @property
    def version(self):
        """The version the requirement starts from, when it has one."""
        match = VERSION.search(self.requirement)
        return tuple(map(int, match.groups())) if match else None


@dataclass(frozen=True)
class Tool:
    """A command-line tool we download by version, pinned in `file` where `version`'s group matches."""

    repo: str
    file: str
    version: str
    tag: str = ""


SECURITY = ".github/workflows/security.yml"
# What isn't here, and why: docs/guides/dependency-updates/tools.md#command-line-tools-we-download.
TOOLS = (
    Tool("mobile-dev-inc/Maestro", "tools/maestro.json", r'"version": "([\d.]+)"', "cli-"),
    Tool("realm/SwiftLint", "tools/swiftlint/pins.json", r'"version": "([\d.]+)"'),
    Tool("gitleaks/gitleaks", SECURITY, r"/gitleaks/releases/download/v([\d.]+)/"),
    Tool("rhysd/actionlint", SECURITY, r"/actionlint/releases/download/v([\d.]+)/"),
    Tool("google/osv-scanner", SECURITY, r"/osv-scanner/releases/download/v([\d.]+)/"),
    Tool("semgrep/semgrep", SECURITY, r"\bsemgrep==([\d.]+)"),
    Tool("zizmorcore/zizmor", SECURITY, r"\bzizmor==([\d.]+)"),
    Tool("vercel-labs/agent-browser", "host/crates/browser/src/pins.json", r'"agentBrowser": "([\d.]+)"'),
    Tool("openai/codex", ".github/workflows/issue-triage.yml", r"\bcodex-version: ([\d.]+)", "rust-"),
)


def tool_pins(read, tools=TOOLS):
    """Each tool's pin, from the files `read` gives. One that isn't found stops the check rather than going unwatched."""
    pins = []
    for tool in tools:
        text = read(tool.file) or ""
        match = re.search(tool.version, text)
        if not match:
            sys.exit(f"{tool.file}: no version of {tool.repo} found; correct TOOLS in tools/check-pins.py")
        pins.append(Pin(f"https://github.com/{tool.repo}", f"exact {match[1]}", tool.file,
                        text.count("\n", 0, match.start(1)) + 1, tool.tag, UPGRADE_TOOL))
    return pins


def normalize(url):
    """One spelling per package: case, a trailing slash and .git don't matter (SwiftPM's identity)."""
    return re.sub(r"(\.git)?/?$", "", url.strip().lower())


def project_pins(text, file=PROJECT):
    """The remote packages under apps/project.yml's top-level `packages:`."""
    return project_packages(text, file)[0]


def project_packages(text, file=PROJECT):
    """(remote pins, local package paths relative to apps/) under apps/project.yml's top-level `packages:`.

    A deliberately small reader for that one block (no YAML library on the runners): names at two spaces, their
    keys at four, trailing ` # comments` dropped. Anything else in the block stops it with a message, rather than
    being misread.
    """
    pins, locals_, current, inside = [], [], None, False

    def close():
        if current and "github" in current and "url" not in current:
            current["url"] = f"https://github.com/{current['github']}"
        if current and "path" in current and "url" not in current:
            locals_.append(current["path"])
        elif current and "url" not in current:
            sys.exit(f"{file}:{current['line']}: package {current['name']} has no url, github or path, which "
                     "check-pins.py can't read")
        elif current:
            kinds = [k for k in current if k in YAML_KINDS or k in ("minVersion", "maxVersion")]
            if "minVersion" in current and "maxVersion" in current:
                requirement = f"range {current['minVersion']}..<{current['maxVersion']}"
            elif len(kinds) == 1 and kinds[0] in YAML_KINDS:
                requirement = f"{YAML_KINDS[kinds[0]]} {current[kinds[0]]}"
            else:
                sys.exit(f"{file}:{current['line']}: package {current['name']} has no single version requirement")
            pins.append(Pin(current["url"], requirement, file, current["line"]))

    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        line = YAML_COMMENT.sub("", line)
        if not line.startswith(" "):
            close()
            current, inside = None, line.rstrip() == "packages:"
            continue
        if not inside:
            continue
        name = re.fullmatch(r"  ([A-Za-z0-9_.-]+):\s*", line)
        field = re.fullmatch(r"    ([A-Za-z]+):\s*(.+?)\s*", line)
        if name:
            close()
            current = {"name": name[1], "line": number}
        elif field and current:
            current[field[1]] = field[2].strip("\"'")
            if field[1] in YAML_KINDS or field[1] == "minVersion":
                current["line"] = number
        else:
            sys.exit(f"{file}:{number}: unexpected line in packages:, which check-pins.py can't read")
    close()
    return pins, locals_


def swift_pins(text, file):
    """The `.package(url:, <requirement>)` lines of a Package.swift."""
    pins = []
    for match in SWIFT_PACKAGE.finditer(text):
        requirement = SWIFT_REQUIREMENT.match(match[2])
        if not requirement:
            sys.exit(f"{file}: can't read the requirement of {match[1]}: {match[2]}")
        if requirement[1] or requirement[3]:
            kind = requirement[1] or requirement[3]
            kind = "from" if kind == "upToNextMajor" else kind
            requirement = f"{kind} {requirement[2] or requirement[4]}"
        else:
            requirement = f"range {requirement[5]}{requirement[6]}{requirement[7]}"
        pins.append(Pin(match[1], requirement, file, text.count("\n", 0, match.start()) + 1))
    return pins


def resolved_versions(text):
    """URL key → version from a Package.resolved."""
    return {normalize(p["location"]): p["state"].get("version") for p in json.loads(text).get("pins", [])}


def mismatches(pins, resolved, used=frozenset()):
    """Messages for every package whose pins disagree, or whose exact pin Package.resolved doesn't hold.

    `used`: the files whose pins the Xcode project resolves; Package.resolved (None when it is missing) must hold each
    of their packages, since Xcode Cloud never resolves packages itself.
    """
    problems, by_key = [], {}
    for pin in pins:
        by_key.setdefault(pin.key, []).append(pin)
    needed = [p for p in pins if p.file in used]
    if resolved is None:
        if needed:
            problems.append((needed[0], f"{RESOLVED} is missing; {RESOLVE}"))
        resolved = {}
    else:
        first = {}
        for pin in needed:
            first.setdefault(pin.key, pin)
        for key, pin in first.items():
            if key not in resolved:
                problems.append((pin, f"{RESOLVED} has no entry for {pin.url}; {RESOLVE}"))
    for key, group in sorted(by_key.items()):
        if len({p.requirement for p in group}) > 1:
            where = ", ".join(f"{p.file}:{p.line} ({p.requirement})" for p in group)
            problems.append((group[0], f"{group[0].url} is pinned differently: {where}; {FIX}"))
        exact = {p.requirement.split(" ", 1)[1] for p in group if p.requirement.startswith("exact ")}
        if len(exact) == 1 and key in resolved and resolved[key] not in exact:
            problems.append((group[0], f"{RESOLVED} resolves {group[0].url} to {resolved[key]}, but it is pinned "
                                       f"to {exact.pop()}; {FIX}"))
    return problems


def plugin_problems(text, resolved_text):
    """(line, message) for each reviewed plugin that isn't the one Package.resolved builds.

    Xcode refuses such a plugin itself (tools/trust-swift-plugins.py); this says so on the pull request that moves the
    package, before anything builds. A plugin nobody listed is only Xcode's to find: naming a package's plugins means
    running its manifest.
    """
    try:
        plugins = json.loads(text)
        incomplete = [p for p in plugins if not all(isinstance(p[key], str) and p[key] for key in PLUGIN_KEYS)]
    except (ValueError, KeyError, TypeError) as error:
        return [(1, f"can't be read ({error!r}): a list of objects, each with {', '.join(PLUGIN_KEYS)} ({PLUGIN_GUIDE})")]
    if incomplete:
        return [(1, f"each plugin needs {', '.join(PLUGIN_KEYS)}, none of them empty ({PLUGIN_GUIDE})")]
    pins = {pin["identity"]: pin for pin in json.loads(resolved_text or "{}").get("pins", [])}
    problems, seen = [], set()
    for plugin in plugins:
        package, name, reviewed = plugin["packageIdentity"], plugin["targetName"], plugin["fingerprint"]
        line = text.count("\n", 0, text.find(f'"{reviewed}"')) + 1
        if (package, name) in seen:
            problems.append((line, f"{name} of {package} is listed twice; keep the entry of the commit in {RESOLVED}"))
        seen.add((package, name))
        if package not in pins:
            problems.append((line, f"{RESOLVED} has no package {package}; take its plugin {name} out"))
            continue
        state = pins[package]["state"]
        if (reviewed, plugin["version"]) != (state["revision"], state.get("version")):
            changes = f"{re.sub(r'[.]git$', '', pins[package]['location'])}/compare/{reviewed}...{state['revision']}"
            problems.append((line, f"{name} was reviewed at {package} {plugin['version']} ({reviewed[:12]}), but the apps now "
                                   f"build {state.get('version')} ({state['revision'][:12]}): read what the plugin runs there "
                                   f"({changes}), then update version, fingerprint ({state['revision']}) and review "
                                   f"({PLUGIN_GUIDE})"))
    return problems


def latest_stable(releases, now, cooldown_days=COOLDOWN_DAYS, tag=""):
    """(newest version past the cooldown, newer ones still inside it) among GitHub releases' JSON.

    Highest version, not the latest published; drafts, prereleases, tags with a suffix (-beta) and those that don't start
    with `tag` are skipped.
    """
    ready, waiting = None, []
    for release in releases:
        name = release.get("tag_name", "")
        match = VERSION.fullmatch(name.removeprefix(tag))
        if release.get("draft") or release.get("prerelease") or not name.startswith(tag) or not match:
            continue
        version = tuple(map(int, match.groups()))
        published = datetime.datetime.fromisoformat(release["published_at"].replace("Z", "+00:00"))
        if now - published >= datetime.timedelta(days=cooldown_days):
            ready = max(ready or version, version)
        else:
            waiting.append((version, published + datetime.timedelta(days=cooldown_days)))
    return ready, sorted(w for w in waiting if ready is None or w[0] > ready)


# The names REST gives these fields. REST itself sends each release's files along: 33 MB for openai/codex.
RELEASES = """query($owner: String!, $repo: String!) { repository(owner: $owner, name: $repo) {
    releases(first: 100, orderBy: {field: CREATED_AT, direction: DESC}) {
        nodes { tag_name: tagName, published_at: publishedAt, prerelease: isPrerelease, draft: isDraft } } } }"""


def fetch_releases(owner, repo):
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if not token:
        raise OSError("GitHub's GraphQL API needs GITHUB_TOKEN or GH_TOKEN")
    query = json.dumps({"query": RELEASES, "variables": {"owner": owner, "repo": repo}}).encode()
    request = urllib.request.Request("https://api.github.com/graphql", query,
                                     {"Authorization": f"Bearer {token}", "User-Agent": "check-pins"})
    with urllib.request.urlopen(request, timeout=20) as response:
        return json.load(response)["data"]["repository"]["releases"]["nodes"]


def show(version):
    return ".".join(map(str, version))


def annotate(level, pin, message):
    if os.environ.get("GITHUB_ACTIONS") == "true":
        print(f"::{level} file={pin.file},line={pin.line}::{message}")
    print(f"{pin.file}:{pin.line}: {level}: {message}", file=sys.stderr if level == "error" else sys.stdout)


def updates(pins, fetch=fetch_releases, now=None):
    """(pin, message) for each newer stable release or failed check. Never raises for network or API errors."""
    now = now or datetime.datetime.now(datetime.UTC)
    found = []
    for pin in pins:
        github = GITHUB.fullmatch(pin.url)
        if not github or not pin.version:
            found.append((pin, f"{pin.url} ({pin.requirement}) isn't a versioned GitHub package; check it by hand"))
            continue
        try:
            ready, waiting = latest_stable(fetch(github[1], github[2]), now, tag=pin.tag)
        except (urllib.error.URLError, http.client.HTTPException, OSError, ValueError, KeyError, TypeError) as error:
            found.append((pin, f"couldn't check {pin.url} for a newer release ({error}); not a failure, check again later"))
            continue
        if not ready:
            found.append((pin, f"{pin.url}: none of its last releases is a stable one {COOLDOWN_DAYS} days old; check it by hand"))
        elif ready > pin.version:
            found.append((pin, f"{pin.url}: {show(ready)} is out (pinned {pin.requirement}); {pin.upgrade}"))
        for version, from_day in waiting:
            if version > pin.version:
                print(f"{pin.file}:{pin.line}: note: {pin.url} {show(version)} is out, offered from "
                      f"{from_day:%Y-%m-%d %H:%M} UTC ({COOLDOWN_DAYS}-day cooldown)")
    return found


def tracked(pattern):
    output = subprocess.run(["git", "ls-files", "--", pattern], cwd=ROOT, capture_output=True, text=True, check=True)
    return output.stdout.split()


def reader(staged):
    """path → text (None when there is none): the working tree, or with `staged` the index (what the commit holds)."""
    def from_disk(path):
        return (ROOT / path).read_text() if (ROOT / path).exists() else None

    def from_index(path):
        shown = subprocess.run(["git", "show", f":{path}"], cwd=ROOT, capture_output=True, text=True, check=False)
        return shown.stdout if shown.returncode == 0 else None

    return from_index if staged else from_disk


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--offline", action="store_true", help="only the agreement check, no network")
    parser.add_argument("--staged", action="store_true", help="read the staged files, not the working tree")
    args = parser.parse_args(argv)
    read = reader(args.staged)

    yml, local_paths = project_packages(read(PROJECT) or "")
    manifests = tracked("*Package.swift")
    pins = yml + [p for f in manifests for p in swift_pins(read(f) or "", f)]
    used = {PROJECT} | {f for f in manifests for path in local_paths
                        if f == (Path("apps") / path / "Package.swift").as_posix()}
    text = read(RESOLVED)
    problems = mismatches(pins, resolved_versions(text) if text is not None else None, used)
    problems += [(Pin("", "", PLUGINS, line), message) for line, message in plugin_problems(read(PLUGINS) or "", text)]
    tools = tool_pins(read)
    for pin, message in problems:
        annotate("error", pin, message)
    if not args.offline:
        for pin, message in updates(yml + tools):
            annotate("warning", pin, message)
    if not problems:
        print(f"check-pins: {len(pins)} Swift pins agree, {len(tools)} tools found")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
