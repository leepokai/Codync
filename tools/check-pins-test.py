"""Self-check for check-pins.py: python3 tools/check-pins-test.py"""

import contextlib
import datetime
import http.client
import importlib.util
import io
import json
import pathlib
import sys
import urllib.error

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("pins", pathlib.Path(__file__).with_name("check-pins.py"))
pins = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pins)

PROJECT = """name: Codync
options:
  bundleIdPrefix: com.pokai
packages:
  Clerk:
    url: https://github.com/clerk/clerk-ios
    exactVersion: 1.5.6
  CodyncKit:
    path: ios/Kit
  # a comment
  WebRTC:
    url: https://github.com/stasel/WebRTC
    exactVersion: 153.0.0
  Ranged:
    url: https://github.com/a/ranged
    minVersion: 1.0.0
    maxVersion: 2.0.0
  Minor:
    url: https://github.com/a/minor
    minorVersion: 1.2.0
configs:
  Debug: debug
"""

# The remote packages under packages:, local ones and other sections left out.
yml = pins.project_pins(PROJECT)
assert [(p.url, p.requirement, p.line) for p in yml] == [
    ("https://github.com/clerk/clerk-ios", "exact 1.5.6", 7),
    ("https://github.com/stasel/WebRTC", "exact 153.0.0", 13),
    ("https://github.com/a/ranged", "range 1.0.0..<2.0.0", 16),
    ("https://github.com/a/minor", "upToNextMinor 1.2.0", 20),
], yml

# Trailing YAML comments, on the heading or a value, are dropped; github: shorthand is a GitHub URL; local
# packages are listed by path.
COMMENTED = """packages: # Swift dependencies
  WebRTC: # Codync Screen
    url: https://github.com/stasel/WebRTC # the Mac
    exactVersion: 153.0.0 # held for Codync Screen
  Short:
    github: a/short
    from: 1.0.0
  CodyncKit:
    path: ios/Kit
"""
remote, local_paths = pins.project_packages(COMMENTED)
assert [(p.url, p.requirement) for p in remote] == [
    ("https://github.com/stasel/WebRTC", "exact 153.0.0"), ("https://github.com/a/short", "from 1.0.0"),
], remote
assert local_paths == ["ios/Kit"], local_paths
try:
    pins.project_pins("packages:\n  A:\n    exactVersion: 1.0.0\n")
    raise AssertionError("a package with no url, github or path should stop the check")
except SystemExit as stop:
    assert "no url, github or path" in str(stop)

# A block it can't read stops it rather than being misread.
try:
    pins.project_pins("packages:\n  - url: x\n")
    raise AssertionError("a list under packages: should stop the check")
except SystemExit as stop:
    assert "unexpected line" in str(stop)
try:
    pins.project_pins("packages:\n  A:\n    url: https://github.com/a/a\n    branch: main\n    exactVersion: 1.0.0\n")
    raise AssertionError("two requirements should stop the check")
except SystemExit as stop:
    assert "no single version requirement" in str(stop)

SWIFT = """let package = Package(
    dependencies: [
        .package(url: "https://github.com/stasel/WebRTC.git", exact: "153.0.0"),
        .package(path: "../Local"),
        .package(url: "https://github.com/a/from", from: "1.0.0"),
        .package(url: "https://github.com/a/major", .upToNextMajor(from: "2.0.0")),
        .package(url: "https://github.com/a/range", "1.0.0"..<"2.0.0"),
        .package(name: "Old", url: "https://github.com/a/exact", .exact("3.0.0")),
    ]
)
"""
swift = pins.swift_pins(SWIFT, "Kit/Package.swift")
assert [(p.requirement, p.line) for p in swift] == [
    ("exact 153.0.0", 3), ("from 1.0.0", 5), ("from 2.0.0", 6), ("range 1.0.0..<2.0.0", 7), ("exact 3.0.0", 8),
], swift

# One identity per package: .git, case and a trailing slash don't make it another.
assert pins.normalize("https://github.com/stasel/WebRTC.git") == pins.normalize("https://github.com/stasel/webrtc/")

# Same version in both places: no problem. A drift fails, naming both places and the fix.
assert pins.mismatches(yml + swift, {}) == []
drifted = pins.swift_pins(SWIFT.replace('exact: "153.0.0"', 'exact: "159.0.0"'), "Kit/Package.swift")
problems = pins.mismatches(yml + drifted, {})
assert len(problems) == 1, problems
assert "apps/project.yml:13 (exact 153.0.0)" in problems[0][1] and "Kit/Package.swift:3 (exact 159.0.0)" in problems[0][1]
assert "xcodegen generate" in problems[0][1]
# A ranged pin elsewhere doesn't agree with an exact one either.
ranged = pins.swift_pins('.package(url: "https://github.com/stasel/WebRTC", from: "153.0.0")', "Other/Package.swift")
assert len(pins.mismatches(yml + ranged, {})) == 1

# Package.resolved must hold each exact pin's version.
webrtc = pins.normalize("https://github.com/stasel/WebRTC")
assert pins.mismatches(yml, {webrtc: "153.0.0"}) == []
stale = pins.mismatches(yml, {webrtc: "152.0.0"})
assert len(stale) == 1 and "resolves" in stale[0][1] and "152.0.0" in stale[0][1]

# Every package the Xcode project resolves (apps/project.yml's and its local packages') needs an entry, and the file
# must exist; other Package.swift files (a separate SwiftPM build) don't.
used = {"apps/project.yml", "Kit/Package.swift"}
everything = {pins.normalize(p.url): p.requirement.split(" ", 1)[1] for p in yml + swift}
assert pins.mismatches(yml + swift, everything, used) == []
missing = pins.mismatches(yml + swift, {k: v for k, v in everything.items() if k != webrtc}, used)
assert len(missing) == 1 and "no entry for https://github.com/stasel/WebRTC" in missing[0][1], missing
assert pins.mismatches(swift, {}, {"apps/project.yml"}) == []
gone = pins.mismatches(yml + swift, None, used)
assert len(gone) == 1 and "is missing" in gone[0][1], gone
assert pins.mismatches(swift, None, {"apps/project.yml"}) == []

# A reviewed plugin (tools/swift-plugins.json) is the one Package.resolved builds: its package at the same commit.
OLD, NEW = "a" * 40, "b" * 40


def reviewed(**changes):
    return {"packageIdentity": "term", "targetName": "InfoPlugin", "version": "1.0.0", "fingerprint": OLD,
            "review": "Reads its own checkout.", **changes}


def plugin_problems(plugins, version="1.0.0", revision=OLD):
    resolved = {"pins": [{"identity": "term", "location": "https://github.com/a/Term.git",
                          "state": {"version": version, "revision": revision}},
                         {"identity": "plain", "location": "https://github.com/a/plain", "state": {"revision": NEW}}]}
    text = plugins if isinstance(plugins, str) else json.dumps(plugins, indent=2)
    return pins.plugin_problems(text, json.dumps(resolved))


assert plugin_problems([reviewed()]) == []
# Packages without a listed plugin pass with nothing to do, whatever moves.
assert plugin_problems([]) == []
# Any other commit of the package needs a new look, with a moved tag and with an unchanged plugin too.
for version in ("1.1.0", "1.0.0"):
    (line, moved), = plugin_problems([reviewed()], version, NEW)
    assert line == 6 and f"https://github.com/a/Term/compare/{OLD}...{NEW}" in moved and "read what the plugin runs" in moved, moved
assert len(plugin_problems([reviewed(version="0.9.0")])) == 1
assert "take its plugin InfoPlugin out" in plugin_problems([reviewed(packageIdentity="gone")])[0][1]
assert "listed twice" in plugin_problems([reviewed(), reviewed()])[0][1]
# A list that can't be read, or an entry that doesn't say what was reviewed, fails.
for broken in ("", "{", "{}x", '["x"]', [{"packageIdentity": "term"}], [reviewed(review="")]):
    assert len(plugin_problems(broken)) == 1, broken

NOW = datetime.datetime(2026, 12, 17, 15, 0, tzinfo=datetime.UTC)


def release(tag, days_ago, prerelease=False, draft=False):
    published = (NOW - datetime.timedelta(days=days_ago)).strftime("%Y-%m-%dT%H:%M:%SZ")
    return {"tag_name": tag, "published_at": published, "prerelease": prerelease, "draft": draft}


# The highest version, not the latest published (a backport can come out after a newer major).
ready, waiting = pins.latest_stable([release("1.7.5", 10), release("1.8.0", 20), release("1.5.9", 8)], NOW)
assert ready == (1, 8, 0), ready
# Prereleases, drafts and suffixed tags are skipped; a v prefix is read.
ready, _ = pins.latest_stable([release("v2.0.0", 30, prerelease=True), release("v1.9.0", 30, draft=True),
                               release("1.9.0-beta.1", 30), release("v1.8.1", 30)], NOW)
assert ready == (1, 8, 1), ready
# Major-only schemes (WebRTC: 159.0.0) compare as numbers.
ready, _ = pins.latest_stable([release("99.0.0", 90), release("158.0.0", 29)], NOW)
assert ready == (158, 0, 0)
# A release younger than the cooldown is held back and listed with the day it's offered.
ready, waiting = pins.latest_stable([release("158.0.0", 29), release("159.0.0", 6)], NOW)
assert ready == (158, 0, 0) and [w[0] for w in waiting] == [(159, 0, 0)], (ready, waiting)


def quiet(call):
    with contextlib.redirect_stdout(io.StringIO()):
        return call()


# A newer stable release is a warning naming the version to move to.
found = quiet(lambda: pins.updates(yml[:2], fetch=lambda o, r: [release("1.8.0", 10), release("159.0.0", 10)], now=NOW))
assert len(found) == 2 and "159.0.0 is out" in found[1][1], found
# Up to date: nothing.
assert quiet(lambda: pins.updates(yml[1:2], fetch=lambda o, r: [release("153.0.0", 90)], now=NOW)) == []
# A network or API error (rate limit) is a warning, never an exception.
for error in (urllib.error.URLError("offline"), urllib.error.HTTPError("u", 403, "rate limited", {}, None),
              TimeoutError("timed out"), http.client.IncompleteRead(b"")):
    def fail(owner, repo, error=error):
        raise error
    found = pins.updates(yml[:1], fetch=fail, now=NOW)
    assert len(found) == 1 and "couldn't check" in found[0][1] and "not a failure" in found[0][1], found
# With no stable release past the cooldown among the last ones, nothing is claimed.
found = quiet(lambda: pins.updates(yml[:1], fetch=lambda o, r: [release("9.0.0", 1), release("2.0.0-beta", 30)], now=NOW))
assert len(found) == 1 and "check it by hand" in found[0][1], found
# A package not on GitHub is reported, not fetched.
other = pins.Pin("https://gitlab.com/a/b", "exact 1.0.0", "apps/project.yml", 1)
assert "by hand" in pins.updates([other], fetch=None, now=NOW)[0][1]

# A tool's version is read where its file has it, and its releases by the tag it gives them: another tool of the same
# repository, or a tag of another shape, isn't a release of it.
tool = pins.Tool("a/tool", "ci.yml", r"\btool==([\d.]+)", "cli-")
(pin,) = pins.tool_pins({"ci.yml": "steps:\n  - run: pipx install tool==2.1.0\n"}.get, [tool])
assert (pin.url, pin.requirement, pin.file, pin.line) == ("https://github.com/a/tool", "exact 2.1.0", "ci.yml", 2), pin
releases = [release("cli-2.14.0", 8), release("cli-2.15.0", 6), release("9.9.9", 30), release("sdk-3.0.0", 30)]
found = quiet(lambda: pins.updates([pin], fetch=lambda o, r: releases, now=NOW))
assert len(found) == 1 and "2.14.0 is out (pinned exact 2.1.0); upgrade its version there" in found[0][1], found
# One that moved stops the check, naming the list to correct.
try:
    pins.tool_pins({"ci.yml": "steps:\n"}.get, [tool])
    raise AssertionError("a tool whose version isn't found should stop the check")
except SystemExit as stop:
    assert "no version of a/tool found; correct TOOLS" in str(stop)

# The repository's own pins agree and its tools are found (what CI and the pre-commit hook run).
assert quiet(lambda: pins.main(["--offline"])) == 0
assert quiet(lambda: pins.main(["--offline", "--staged"])) == 0

print("check-pins: ok")
