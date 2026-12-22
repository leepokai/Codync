"""Self-check for security-scan.py: python3 tools/security-scan-test.py. Runs without the scanners installed (CI's
tool tests have none): it checks the diffing, the lockfile source check, the allow markers, a missing tool and the
outputs on a scratch repository."""

import importlib.util
import json
import os
import pathlib
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("security_scan", pathlib.Path(__file__).with_name("security-scan.py"))
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

# A git hook runs this with GIT_DIR and friends pointing at the real repository: clear them for the scratch one.
for name in [n for n in os.environ if n.startswith("GIT_")]:
    del os.environ[name]

# Only what the base lacks counts, one for one: line numbers are not part of the key.
f = lambda where, message: mod.finding("t", mod.HIGH, where, message)  # noqa: E731
key = lambda x: (x["where"].split(":")[0], x["message"])  # noqa: E731
new = mod.new_only([f("a:9", "x"), f("a:12", "x"), f("b:1", "y")], [f("a:3", "x")], key)
assert [x["where"] for x in new] == ["a:12", "b:1"], new
# Semgrep's key holds the matched lines: a URL swapped for another in place is new, the same line moved is not.
coded = lambda where, code: {**mod.finding("semgrep", mod.WARN, where, "New capability", "url"), "code": code}  # noqa: E731
semgrep_key = lambda x: (x["rule"], x["where"].split(":")[0], x["message"], x["code"])  # noqa: E731
new = mod.new_only([coded("a:5", 'u = "https://evil.dev"'), coded("a:9", 'v = "https://api.codync.dev"')],
                   [coded("a:2", 'v = "https://api.codync.dev"'), coded("a:3", 'u = "https://api.codync.dev"')], semgrep_key)
assert [x["where"] for x in new] == ["a:5"], new
# A call over several lines whose first line stays: a changed argument below it is still new.
new = mod.new_only([coded("a:4", 'run(\n["curl", url]\n)')], [coded("a:4", 'run(\n["git", "status"]\n)')], semgrep_key)
assert [x["where"] for x in new] == ["a:4"], new

# A git package listed by its whole URL is trusted; one that only starts the same way is not.
with tempfile.TemporaryDirectory() as tree:
    pins = [{"location": "https://github.com/rarestype/h"}, {"location": "https://github.com/rarestype/hx"}]
    pathlib.Path(tree, "Package.resolved").write_text(json.dumps({"pins": pins}, indent=2))
    found = [x["message"] for x in mod.lock_sources(tree, ["Package.resolved"])]
    assert found == ["fetches from https://github.com/rarestype/hx"], found

# A config the base doesn't have yet falls back to the tool's defaults.
assert mod.config_args("--config", pathlib.Path("/nonexistent")) == []
assert mod.config_args("--config", pathlib.Path("/nonexistent"), "--no-config") == ["--no-config"]

# A tool that exits non-zero and prints nothing broke (a config it can't read): that is never a clean result.
assert mod.run([sys.executable, "-c", "print('[1]'); raise SystemExit(1)"]).strip() == "[1]"
try:
    mod.run([sys.executable, "-c", "import sys; sys.exit('config error')"])
    raise AssertionError("a tool that failed without output read as clean")
except RuntimeError as error:
    assert "config error" in str(error), error

with tempfile.TemporaryDirectory() as repo:
    repo = pathlib.Path(repo)

    def git(*args):
        return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True).stdout.strip()

    def write(path, text):
        (repo / path).parent.mkdir(parents=True, exist_ok=True)
        (repo / path).write_text(text)

    git("init", "-q")
    write("web/package-lock.json", json.dumps({"packages": {"node_modules/a": {"resolved": "https://registry.npmjs.org/a/-/a-1.tgz"}}}, indent=2))
    write("host/Cargo.lock", 'source = "registry+https://github.com/rust-lang/crates.io-index"\n')
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base")
    base = git("rev-parse", "HEAD")

    # The change: a git dependency in each lockfile, a marked line, a second commit on top.
    write("web/package-lock.json", json.dumps({"packages": {
        "node_modules/a": {"resolved": "https://registry.npmjs.org/a/-/a-1.tgz"},
        "node_modules/b": {"resolved": "git+ssh://git@github.com/someone/b.git#abc"}}}))
    write("host/Cargo.lock", 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
          'source = "git+https://github.com/someone/c?rev=1#1234"\n')
    # A file name git would quote (non-ASCII) is scanned like any other.
    write("w\u00e9b/package-lock.json", json.dumps({"packages": {"node_modules/d": {"resolved": "https://evil.example/d.tgz"}}}))
    write("web/fake.ts", 'const key = "x" // secret-scan: allow\n')
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "head")
    head = git("rev-parse", "HEAD")

    cwd = os.getcwd()
    os.chdir(repo)
    mod.shutil.which = lambda name: None  # no scanner installed
    try:
        findings, timings, files = mod.scan(base, head, honour_markers=False, config_ref=base)
        ours, _, _ = mod.scan(base, head, honour_markers=True, config_ref=base)
    finally:
        os.chdir(cwd)

    assert files == 4, files
    missing = sorted(x["tool"] for x in findings if x["rule"] == "missing")
    assert missing == ["actionlint", "gitleaks", "osv-scanner", "semgrep", "zizmor"], missing
    sources = sorted((x["where"], x["message"]) for x in findings if x["tool"] == "lockfile")
    assert sources == [("host/Cargo.lock", "fetches from git+https://github.com/someone/c?rev=1"),
                       ("web/package-lock.json", "fetches from git+ssh://git@github.com/someone/b.git"),
                       ("w\u00e9b/package-lock.json", "fetches from https://evil.example/d.tgz")], sources
    assert all(x["level"] == mod.HIGH for x in findings if x["tool"] == "lockfile")
    marked = [x["where"] for x in findings if x["tool"] == "allow-marker"]
    assert marked == ["web/fake.ts:1"], marked
    # Our own branches honour the marker.
    assert not [x for x in ours if x["tool"] == "allow-marker"], ours

    text = mod.summary(findings, timings, files, base, head)
    assert text.startswith("## Security scan: 3 high, 6 warning(s)"), text
    report = mod.sarif(findings)
    lockfile_run = next(r for r in report["runs"] if r["tool"]["driver"]["name"] == "lockfile")
    assert lockfile_run["results"][0]["level"] == "error"
    assert lockfile_run["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] in ("host/Cargo.lock", "web/package-lock.json")
    gitleaks_run = next(r for r in report["runs"] if r["tool"]["driver"]["name"] == "gitleaks")
    assert "locations" not in gitleaks_run["results"][0], gitleaks_run

    # The export ignores the change's archive attributes and writes links as plain files: a change can neither hide a
    # file with export-ignore nor make the trusted .semgrepignore land outside the scratch folder.
    outside = repo / "outside.txt"
    outside.write_text("keep\n")
    write(".gitattributes", "web/hidden.ts export-ignore\n")
    write("web/hidden.ts", "x\n")
    write(".semgrepignore", "base\n")
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "attributes")
    git("rm", "-q", ".semgrepignore")
    os.symlink(str(outside), repo / ".semgrepignore")
    git("add", "-A", "--", ".semgrepignore")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "link")
    linked = git("rev-parse", "HEAD")
    with tempfile.TemporaryDirectory() as into:
        into = pathlib.Path(into)
        os.chdir(repo)
        try:
            present = mod.export(linked, ["web/hidden.ts", ".semgrepignore"], into)
            mod.shutil.which = lambda name: None
            mod.scan(base, linked, honour_markers=True, config_ref="HEAD~1")
        finally:
            os.chdir(cwd)
        assert sorted(present) == [".semgrepignore", "web/hidden.ts"], present
        assert (into / "web/hidden.ts").read_text() == "x\n"
        assert not (into / ".semgrepignore").is_symlink() and (into / ".semgrepignore").read_text() == str(outside)
    assert outside.read_text() == "keep\n", outside.read_text()

    # Semgrep's errors (a file it could not parse), once per file and kind, are warnings, never a clean scan; a partial
    # parse (a shell snippet in a workflow) still scanned the file.
    (repo / "semgrep.json").write_text(json.dumps({"results": [], "errors": [
        {"type": "Syntax error", "path": "a.ts", "message": "could not parse"},
        {"type": "Syntax error", "path": "a.ts", "message": "again"},
        {"type": ["PartialParsing", []], "path": "b.yml", "message": "snippet"}]}))
    fake = repo / "fake-semgrep"
    fake.write_text(f"#!/bin/sh\ncat '{repo / 'semgrep.json'}'\nexit 2\n")
    fake.chmod(0o755)
    real_run = mod.subprocess.run
    mod.subprocess.run = lambda args, **kw: real_run([str(fake), *args[1:]], **kw) if args[0] == "semgrep" else real_run(args, **kw)
    try:
        problems = []
        assert mod.semgrep(repo, repo / "no-rules.yml", problems) == []
        assert [(x["where"], x["rule"]) for x in problems] == [("a.ts", "error")], problems
    finally:
        mod.subprocess.run = real_run

    # Our capability rules come from the base's copy (CONFIGS) and run beside p/default; a base without them runs
    # p/default alone. Each result carries the line it matched, read from the scanned tree.
    (repo / "c.ts").write_text("const a = 1\nfetch('https://evil.dev')\nspawn(\n  'curl',\n)\n")
    (repo / "semgrep.json").write_text(json.dumps({"errors": [], "results": [{
        "check_id": "config.tools.semgrep.network-js", "path": "c.ts", "start": {"line": 2}, "end": {"line": 2},
        "extra": {"message": "New capability, a network connection"}}, {
        "check_id": "config.tools.semgrep.command-js", "path": "c.ts", "start": {"line": 3}, "end": {"line": 5},
        "extra": {"message": "New capability, a command"}}]}))
    seen = []
    mod.subprocess.run = lambda args, **kw: (seen.append(args), real_run([str(fake), *args[1:]], **kw))[1] \
        if args[0] == "semgrep" else real_run(args, **kw)
    try:
        rules = repo / "config" / "capabilities.yml"
        rules.parent.mkdir()
        rules.write_text("rules: []\n")
        found = mod.semgrep(repo, rules, [])
        mod.semgrep(repo, repo / "no-rules.yml", [])
    finally:
        mod.subprocess.run = real_run
    assert [(x["where"], x["rule"], x["code"]) for x in found] == [
        ("c.ts:2", "network-js", "fetch('https://evil.dev')"), ("c.ts:3", "command-js", "spawn(\n'curl',\n)")], found
    configs = [[a for i, a in enumerate(args) if i and args[i - 1] == "--config"] for args in seen]
    assert configs == [["p/default", str(rules)], ["p/default"]], configs
    assert "tools/semgrep/capabilities.yml" in mod.CONFIGS
    assert mod.matched_lines(repo, "c.ts", 9, 9) == "" and mod.matched_lines(repo, "gone.ts", 1, 1) == ""

    # osv-scanner always gets --config: the base's osv-scanner.toml, else an empty one, never the one the change puts
    # beside its lockfile (osv-scanner's own lookup), so a change can't ignore its own advisories.
    seen = []
    mod.subprocess.run = lambda args, **kw: (seen.append(args), real_run(["echo", "{}"], **kw))[1] \
        if args[0] == "osv-scanner" else real_run(args, **kw)
    try:
        base_config = repo / "osv-config" / "osv-scanner.toml"
        base_config.parent.mkdir()
        base_config.write_text("[[IgnoredVulns]]\nid = \"X\"\nreason = \"r\"\n")
        assert mod.osv(repo, ["package-lock.json"], base_config) == []
        missing = repo / "no-config" / "osv-scanner.toml"
        assert mod.osv(repo, ["package-lock.json"], missing) == []
        assert missing.read_text() == ""
        assert len(seen) == 2, seen
        for args, config in zip(seen, [base_config, missing]):
            assert args[args.index("--config") + 1] == str(config), args
    finally:
        mod.subprocess.run = real_run
    assert "osv-scanner.toml" in mod.CONFIGS

    # A scan that breaks (a revision git doesn't have) exits 3, never the 1 that means "warnings only".
    broke = subprocess.run([sys.executable, str(pathlib.Path(__file__).with_name("security-scan.py")),
                            "--base", "no-such-rev", "--head", head], cwd=repo, capture_output=True, text=True)
    assert broke.returncode == 3, (broke.returncode, broke.stderr)

# A pull request's scan leaves its result in the git folder, as canonical JSON the workflow can hash: the PR, its head,
# the base commit and that branch on GitHub now, this script's blob and dev's, each tool's state, every finding with an id.
with tempfile.TemporaryDirectory() as repo:
    repo = pathlib.Path(repo)

    def git(*args):
        return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True).stdout.strip()

    git("init", "-q", "-b", "dev")
    (repo / "tools").mkdir()
    (repo / "tools/security-scan.py").write_bytes(pathlib.Path(mod.__file__).read_bytes())
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "dev")
    git("remote", "add", "origin", str(repo))
    git("fetch", "-q", "origin", "dev")
    dev = git("rev-parse", "dev")
    cwd = os.getcwd()
    os.chdir(repo)
    try:
        path = mod.result_path(7)
        assert path == pathlib.Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")) / "codync-security-scan" / "pr-7.json", path
        found = [mod.finding("gitleaks", mod.HIGH, "a.ts:3", "AWS key", "aws"), mod.finding("semgrep", mod.WARN, "b.ts", "did not finish: x", "error"),
                 mod.finding("zizmor", mod.WARN, "-", "not installed", "missing"), mod.finding("semgrep", mod.WARN, "c.ts:1", "New capability", "url")]
        found[3]["code"] = "fetch(x)"
        result = mod.scan_result("7", "h" * 40, "m" * 40, "dev", dev, found, {"gitleaks": 0.1, "semgrep": 1.0}, 2)
        assert (result["pr"], result["head"], result["base_branch"], result["base_commit"], result["base_live"]) == (7, "h" * 40, "dev", dev, dev), result
        assert result["script"] == result["script_at_dev"], result
        assert result["tools"] == {"gitleaks": "ran", "actionlint": "skipped", "zizmor": "missing", "semgrep": "partial", "osv-scanner": "skipped"}, result["tools"]
        assert [f["id"] for f in result["findings"]] == ["S1", "S2", "S3", "S4"] and "code" not in result["findings"][3], result["findings"]
        mod.write_result(path, {**result, "findings": [{**result["findings"][0], "message": "caf\u00e9"}]})
        text = path.read_text()
        assert text.isascii() and "\n" not in text and text.startswith('{"base_branch":"dev",'), text
        assert json.loads(text)["findings"][0]["message"] == "caf\u00e9"
        # The result names the commit the configs came from, not where origin/dev points by the end (another fetch
        # may have moved it), so a scan on older configs reads as stale.
        older = mod.scan_result("7", "h" * 40, "m" * 40, "dev", "o" * 40, [], {}, 0)
        assert (older["base_commit"], older["base_live"]) == ("o" * 40, dev), older
        # Each run writes its own partial file: one left by another scan of the same PR is neither used nor removed.
        other = path.parent / "pr-7.partial"
        other.write_text("another run")
        mod.write_result(path, older)
        assert json.loads(path.read_text())["base_commit"] == "o" * 40 and other.read_text() == "another run"
        assert sorted(p.name for p in path.parent.iterdir()) == ["pr-7.json", "pr-7.partial"], list(path.parent.iterdir())
        other.unlink()
        # A scan that stops before its result (a head that moved off --head) leaves no file, not the last one.
        mod.pull_request = lambda number, pinned: sys.exit(3)
        try:
            mod.main(["7", "--head", "x" * 40])
            raise AssertionError("a moved head went on")
        except SystemExit as stop:
            assert stop.code == 3
        assert not path.exists(), "an earlier result stayed behind"
    finally:
        os.chdir(cwd)

print("security-scan: all checks passed")
