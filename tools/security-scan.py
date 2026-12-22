"""Security scanners over what a pull request adds (docs/guides/security-check.md#tools): gitleaks on its commits,
actionlint and zizmor on the workflows it changes, Semgrep on the files it changes, osv-scanner and a source check on
the lockfiles it changes. Only findings the change adds count: each tool also reads the base's copy of the same
files, and what it already found there drops out. Nothing from the change runs: its files are written
from their blobs into a scratch folder, never checked out, and every tool's config comes from the base.

    python3 tools/security-scan.py <pr-number> [--head SHA]     # an outside PR (fetched, not checked out)
    python3 tools/security-scan.py --base REV --head REV         # any range (CI)
    options: --summary FILE (Markdown), --sarif FILE, --config-ref REV (a range only: where the tool configs come
    from, by default --base; a PR's always come from its base branch)

A pull request's scan also leaves its result as JSON in the repository's git folder, `<git common dir>/codync-security-
scan/pr-<n>.json` (result_path; removed first, so a scan that stops leaves none): the PR, its head, the base commit
its configs came from and that branch's commit on GitHub when it finished, this script's blob and dev's, each tool's state and
every finding with an id. review-issue-pr decides the hold from that file, never from an agent's retelling of it
(docs/guides/issue-pr-review.md#the-scan-result).

Exit 0: nothing found. 1: warnings only (the reviewer judges them). 2: a high finding (the item waits for the
maintainer; CI fails). 3: the scan itself broke. A tool that is missing or fails is a warning saying the check
didn't run."""

import json
import re
from collections import Counter
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path

HIGH, WARN = "high", "warn"
# Tool configs, always read from the base: a change can't tune the scan of itself.
CONFIGS = [".gitleaks.toml", ".github/zizmor.yml", ".github/actionlint.yaml", ".semgrepignore", "osv-scanner.toml", "tools/semgrep/capabilities.yml"]
WORKFLOW = re.compile(r"^\.github/workflows/[^/]+\.ya?ml$")
LOCKFILE = re.compile(r"(^|/)(package-lock\.json|Cargo\.lock|bun\.lock|pnpm-lock\.yaml|yarn\.lock|Package\.resolved|gradle\.lockfile|go\.sum|uv\.lock|poetry\.lock|requirements[^/]*\.txt)$")
# Semgrep's p/default rules we leave out, each for its reason.
SEMGREP_EXCLUDED = [
    # zizmor owns action pinning, with our policy (GitHub's own actions may float on a tag).
    "yaml.github-actions.security.github-actions-mutable-action-tag.github-actions-mutable-action-tag",
    # repo-lint's hidden-unicode and tools/pr-security-scan.py own invisible characters.
    "generic.unicode.security.bidi.contains-bidirectional-characters",
    # Audit rules whose every hit in this tree was a false positive: regexes built from our own constants, console
    # format strings, urllib calls in our release tools.
    "javascript.lang.security.audit.detect-non-literal-regexp.detect-non-literal-regexp",
    "javascript.lang.security.audit.unsafe-formatstring.unsafe-formatstring",
    "python.lang.security.audit.dynamic-urllib-use-detected.dynamic-urllib-use-detected",
]
# Where a lockfile may fetch from; anything else is a new source to explain. Git packages are listed one by one, whole
# URL, once a person read them, with why they are here.
TRUSTED_SOURCES = [
    r"registry\+https://github\.com/rust-lang/crates\.io-index",
    r"https://registry\.npmjs\.org/",
    # SwiftTerm 1.99's PortableGraphics trait (Linux, Windows, WASI, Android only: never built for iOS): plain Swift
    # libraries, no plugins or build scripts.
    r"https://github\.com/tayloraswift/swift-png$",
    r"https://github\.com/rarestype/h$",
]
# Lines a change marks as made-up secrets: honoured on our own branches, shown to the reviewer of an outside one.
ALLOW_MARKERS = re.compile(r"gitleaks:allow|secret-scan: allow")
INSTALL = {"gitleaks": "gitleaks", "actionlint": "actionlint", "zizmor": "zizmor", "semgrep": "semgrep", "osv-scanner": "osv-scanner"}


def finding(tool, level, where, message, rule=""):
    return {"tool": tool, "level": level, "where": where, "message": message, "rule": rule}


def git(*args, cwd=None):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True).stdout


def run(args, cwd=None, empty=None):
    """A tool's stdout; a tool exits non-zero when it finds something, so only a failure with no output raises (or
    prints `empty` when its error says there was nothing to read): gitleaks and zizmor exit 1 on a config they
    can't read, which must not read as a clean result."""
    done = subprocess.run(args, cwd=cwd, capture_output=True, text=True)
    if empty is not None and empty[0] in done.stderr:
        return empty[1]
    if done.returncode != 0 and not done.stdout.strip():
        raise RuntimeError(f"{args[0]} exited {done.returncode}: {done.stderr.strip()[:300]}")
    return done.stdout


def export(rev, paths, into):
    """The files of `paths` that exist at `rev`, written under `into` as plain files straight from their blobs: nothing
    checked out, no hooks, filters or archive attributes (a change's `export-ignore` can't hide a file from the scan),
    and a symlink is written as a file holding its target, so nothing in the scratch folder points outside it."""
    into.mkdir(parents=True, exist_ok=True)
    root = into.resolve()
    entries = git("ls-tree", "-r", "-z", rev, "--", *paths).split("\0") if paths else []
    # `<mode> <type> <oid>\t<path>`; a submodule (a commit) has no file to scan.
    blobs = [(meta.split()[2], path) for meta, _, path in (e.partition("\t") for e in entries if e) if meta.split()[1] == "blob"]
    if not blobs:
        return []
    out = subprocess.run(["git", "cat-file", "--batch"], input="".join(f"{oid}\n" for oid, _ in blobs).encode(),
                         check=True, capture_output=True).stdout
    at = 0
    for _, path in blobs:
        header_end = out.index(b"\n", at)
        size = int(out[at:header_end].split()[2])
        target = (into / path).resolve()
        if root not in target.parents:
            raise ValueError(f"{rev} has a path outside the tree: {path!r}")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(out[header_end + 1:header_end + 1 + size])
        at = header_end + 1 + size + 1
    return [path for _, path in blobs]


def config_args(flag, path, otherwise=None):
    """The flag naming the base's config file; a base that has none yet runs the tool's defaults."""
    return [flag, str(path)] if path.exists() else [otherwise] if otherwise else []


def new_only(head, base, key):
    """Head findings past the number the base has of the same key (line numbers left out, as they shift)."""
    left = Counter(key(f) for f in base)
    new = []
    for f in head:
        if left[key(f)]:
            left[key(f)] -= 1
        else:
            new.append(f)
    return new


# --- the tools: each returns findings for one tree (or, for gitleaks, the commit range) ---

def gitleaks(base, head, config, honour_markers):
    with tempfile.NamedTemporaryFile(suffix=".json") as report:
        args = ["gitleaks", "git", "--no-banner", "--redact", "--exit-code", "0", "--log-level", "error",
                *config_args("--config", config), "--log-opts", f"{base}..{head}", "--report-format", "json",
                "--report-path", report.name]
        run(args + ([] if honour_markers else ["--ignore-gitleaks-allow"]))
        leaks = json.loads(Path(report.name).read_text() or "[]")
    return [finding("gitleaks", HIGH, f"{x['File']}:{x['StartLine']} ({x['Commit'][:9]})", x["Description"], x["RuleID"])
            for x in leaks]


def actionlint(tree, files, config):
    if not files:
        return []
    out = run(["actionlint", "-format", "{{json .}}", *config_args("-config-file", config), *files], cwd=tree)
    return [finding("actionlint", HIGH, f"{e['filepath']}:{e['line']}", e["message"], e["kind"])
            for e in json.loads(out or "[]")]


def zizmor(tree, files, config):
    if not files:
        return []
    out = run(["zizmor", "--offline", "--quiet", "--no-progress", "--format", "json", "--min-severity", "low",
               *config_args("--config", config, "--no-config"), *files], cwd=tree)
    found = []
    for x in json.loads(out or "[]"):
        where = x["locations"][0]["concrete"]
        path = re.search(r"\.github/workflows/[^\"']+?\.ya?ml", json.dumps(x["locations"][0]["symbolic"]["key"]))
        severity = x["determinations"]["severity"]
        found.append(finding("zizmor", HIGH if severity in ("Medium", "High") else WARN,
                             f"{path.group(0) if path else '?'}:{where['location']['start_point']['row'] + 1}",
                             f"{x['desc']} ({severity}): {(where.get('feature') or '').strip().splitlines()[0][:120] if where.get('feature') else ''}",
                             x["ident"]))
    return found


def semgrep(tree, rules, problems):
    """Semgrep's findings, from p/default and our own new-capability rules (`rules`, the base's copy; a base without
    them runs p/default alone); the files or rules it could not finish (its `errors`, or a failed run) go to `problems`
    as warnings, so a partial scan never reads as a clean one."""
    args = ["semgrep", "scan", "--config", "p/default", *config_args("--config", rules), "--metrics", "off", "--json",
            "--quiet", "--disable-version-check"]
    for rule in SEMGREP_EXCLUDED:
        args += ["--exclude-rule", rule]
    done = subprocess.run(args + ["."], cwd=tree, capture_output=True, text=True)
    if not done.stdout.strip():
        raise RuntimeError(f"semgrep exited {done.returncode}: {done.stderr.strip()[:300]}")
    out = json.loads(done.stdout)
    errors = out.get("errors") or []
    # A partial parse (a shell snippet inside a workflow it can't read) still scanned the file: left out. The rest (a
    # file it couldn't parse, a timeout, a rule that broke) once per file and kind.
    unfinished = {(e.get("path") or "-", e["type"] if isinstance(e.get("type"), str) else "?"): e for e in errors
                  if not (isinstance(e.get("type"), list) and e["type"][:1] == ["PartialParsing"])}
    for (where, _), error in unfinished.items():
        message = (error.get("message") or error.get("type") or "?").strip().splitlines()[0][:200]
        problems.append(finding("semgrep", WARN, where, f"did not finish: {message}", "error"))
    if done.returncode != 0 and not errors:
        problems.append(finding("semgrep", WARN, "-", f"exited {done.returncode}: {done.stderr.strip()[:300]}", "error"))
    # `code` is every line it matched, for the base/head comparison only (never printed): a URL, command or argument
    # changed in place, on any line of a call that spans several, is a new finding, not the same one at the same count.
    return [{**finding("semgrep", WARN, f"{x['path']}:{x['start']['line']}",
                       x["extra"]["message"].strip().splitlines()[0][:200], x["check_id"].rsplit(".", 1)[-1]),
             "code": matched_lines(tree, x["path"], x["start"]["line"], x.get("end", x["start"])["line"])}
            for x in out.get("results", [])]


def matched_lines(tree, path, start, end):
    """The stripped text of lines `start` to `end` (1-based, inclusive) in the tree's copy of `path`, joined by
    newlines, or "" when it can't be read."""
    try:
        lines = (Path(tree) / path).read_text(errors="replace").splitlines()
    except OSError:
        return ""
    return "\n".join(line.strip() for line in lines[max(start, 1) - 1:end])


def osv(tree, files, config):
    if not files:
        return []
    # Always the base's osv-scanner.toml (its ignores each have a reason and an expiry), an empty one when the base has
    # none: without --config osv-scanner reads one beside each lockfile, so the change could ignore its own advisories.
    if not config.exists():
        config.parent.mkdir(parents=True, exist_ok=True)
        config.touch()
    args = ["osv-scanner", "scan", "source", "--format", "json", "--verbosity", "error", "--config", str(config)]
    for f in files:
        args += ["--lockfile", f]
    # A lockfile with no packages (a new project's first one) is nothing to scan, not a failure.
    out = json.loads(run(args, cwd=tree, empty=("No package sources found", "{}")) or "{}")
    found = []
    for result in out.get("results") or []:
        path = Path(result["source"]["path"]).resolve().relative_to(Path(tree).resolve())
        for pkg in result.get("packages", []):
            scores = {i: g.get("max_severity") for g in pkg.get("groups", []) for i in g.get("ids", [])}
            for vuln in pkg.get("vulnerabilities", []):
                score = scores.get(vuln["id"]) or ""
                high = bool(score) and float(score) >= 7
                found.append(finding("osv-scanner", HIGH if high else WARN, str(path),
                                     f"{pkg['package']['name']} {pkg['package']['version']}: {vuln['id']} "
                                     f"(CVSS {score or '?'}) {vuln.get('summary', '')[:100]}", vuln["id"]))
    return found


def lock_sources(tree, files):
    """Where each changed lockfile fetches from, other than crates.io and npm: git URLs, other registries, tarballs."""
    trusted = re.compile("|".join(TRUSTED_SOURCES))
    found = []
    for f in files:
        text = (Path(tree) / f).read_text(errors="replace")
        sources = re.findall(r'^source = "([^"]+)"', text, re.M) + re.findall(r'"resolved":\s*"([^"]+)"', text) + \
            re.findall(r'"location"\s*:\s*"([^"]+)"', text)
        for source in sorted(set(sources)):
            if not trusted.match(source):
                found.append(finding("lockfile", HIGH, f, f"fetches from {source.split('#')[0]}", "source"))
    return found


def allow_markers(base, head, files):
    """Added lines that mark a secret as made-up, which also silence gitleaks: shown so a person checks them."""
    diff = git("-c", "core.quotePath=false", "diff", "-U0", base, head, "--", *files) if files else ""
    found, path, line = [], "?", 0
    for text in diff.splitlines():
        if text.startswith("+++ b/"):
            path = text[6:]
        elif m := re.match(r"@@ -\S+ \+(\d+)", text):
            line = int(m.group(1)) - 1
        elif text.startswith("+"):
            line += 1
            if ALLOW_MARKERS.search(text):
                found.append(finding("allow-marker", WARN, f"{path}:{line}", "line marked as a made-up secret: check it is one", "marker"))
    return found


# --- the scan ---

def tool(name, step, timings, problems):
    """Runs one tool step, timing it; a missing or failing tool becomes a warning that it didn't run."""
    if not shutil.which(name):
        problems.append(finding(name, WARN, "-", f"not installed, so not run (brew install {INSTALL[name]})", "missing"))
        return []
    start = time.monotonic()
    try:
        return step()
    except (RuntimeError, OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        problems.append(finding(name, WARN, "-", f"failed, so not run: {error}", "error"))
        return []
    finally:
        timings[name] = timings.get(name, 0) + time.monotonic() - start


def scan(base, head, honour_markers, config_ref):
    # -z: a name git would quote (non-ASCII, a quote, a newline) stays as it is, so it is scanned like any other.
    changed = [p for p in git("diff", "-z", "--name-only", "--no-renames", "--diff-filter=d", base, head).split("\0") if p]
    workflows = [p for p in changed if WORKFLOW.search(p)]
    locks = [p for p in changed if LOCKFILE.search(p)]
    timings, problems, found = {}, [], []
    with tempfile.TemporaryDirectory(prefix="security-scan-") as scratch:
        scratch = Path(scratch)
        config = scratch / "config"
        export(config_ref, CONFIGS, config)
        trees = {}
        for side, rev in (("base", base), ("head", head)):
            trees[side] = scratch / side
            export(rev, changed, trees[side])
            # The base's ignore file, whatever the change did to its own (export wrote plain files only, so this
            # replaces a file in the scratch folder, never what a link points to).
            ignore = trees[side] / ".semgrepignore"
            ignore.unlink(missing_ok=True)
            if (config / ".semgrepignore").exists():
                shutil.copyfile(config / ".semgrepignore", ignore)
        on_disk = {side: [p for p in workflows if (trees[side] / p).exists()] for side in trees}
        locks_on = {side: [p for p in locks if (trees[side] / p).exists()] for side in trees}

        def both(step, key):
            return new_only(step("head"), step("base"), key)

        found += tool("gitleaks", lambda: gitleaks(base, head, config / ".gitleaks.toml", honour_markers), timings, problems)
        found += tool("actionlint", lambda: both(lambda s: actionlint(trees[s], on_disk[s], config / ".github/actionlint.yaml"),
                                                 lambda f: (f["where"].split(":")[0], f["message"])), timings, problems)
        found += tool("zizmor", lambda: both(lambda s: zizmor(trees[s], on_disk[s], config / ".github/zizmor.yml"),
                                             lambda f: (f["rule"], f["where"].split(":")[0], f["message"])), timings, problems)
        if changed:
            # Only the head's unfinished files are warnings: the base's don't touch the change.
            found += tool("semgrep", lambda: both(lambda s: semgrep(trees[s], config / "tools/semgrep/capabilities.yml", problems if s == "head" else []),
                                                  lambda f: (f["rule"], f["where"].split(":")[0], f["message"], f["code"])), timings, problems)
        found += tool("osv-scanner", lambda: both(lambda s: osv(trees[s], locks_on[s], config / "osv-scanner.toml"),
                                                  lambda f: (f["where"], f["rule"])), timings, problems)
        found += new_only(lock_sources(trees["head"], locks_on["head"]), lock_sources(trees["base"], locks_on["base"]),
                          lambda f: (f["where"], f["message"]))
    if not honour_markers:
        found += allow_markers(base, head, changed)
    return problems + found, timings, len(changed)


def summary(findings, timings, files, base, head):
    high = [f for f in findings if f["level"] == HIGH]
    warn = [f for f in findings if f["level"] == WARN]
    lines = [f"## Security scan: {len(high)} high, {len(warn)} warning(s)",
             f"{base[:9]}..{head[:9]}, {files} changed file(s). " +
             ", ".join(f"{name} {seconds:.1f}s" for name, seconds in timings.items())]
    for f in high + warn:
        lines.append(f"- **{f['level']}** {f['tool']} `{f['where']}` {f['rule']}: {f['message']}")
    if not findings:
        lines.append("Nothing found. A clean scan doesn't replace reading the diff.")
    return "\n".join(lines) + "\n"


def sarif(findings):
    runs = {}
    for f in findings:
        path, _, line = f["where"].partition(":")
        result = {"ruleId": f["rule"] or f["tool"], "level": "error" if f["level"] == HIGH else "warning",
                  "message": {"text": f["message"]}}
        if path not in ("-", "?"):
            region = {"startLine": int(m.group(0))} if (m := re.match(r"\d+", line)) else {}
            result["locations"] = [{"physicalLocation": {"artifactLocation": {"uri": path}, **({"region": region} if region else {})}}]
        runs.setdefault(f["tool"], []).append(result)
    return {"version": "2.1.0", "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
            "runs": [{"tool": {"driver": {"name": name}}, "results": results} for name, results in runs.items()]}


def pull_request(number, pinned):
    """The PR's merge base with its base branch, its head, its base branch and that branch's commit, fetched without a
    checkout. The commit is resolved once, here: the configs come from it and the result names it, even if another
    fetch moves `origin/<branch>` while the scan runs."""
    about = json.loads(subprocess.run(["gh", "pr", "view", number, "--json", "headRefOid,baseRefName"],
                                      check=True, capture_output=True, text=True).stdout)
    head = about["headRefOid"]
    if pinned and pinned != head:
        print(f"the PR's head is {head}, not the pinned {pinned}: it moved; check the new head", file=sys.stderr)
        sys.exit(3)
    # dev too: the result names dev's copy of this script, whatever the PR's base.
    git("fetch", "-q", "origin", *sorted({about["baseRefName"], "dev"}), f"pull/{number}/head")
    branch = about["baseRefName"]
    base = git("rev-parse", f"origin/{branch}").strip()
    return git("merge-base", base, head).strip(), head, branch, base


def result_path(number):
    """Where the scan of pull request `number` leaves its result: in the git folder all worktrees share, so it is the
    same file whichever worktree ran it, and no branch's files can hold it."""
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir").strip()) / "codync-security-scan" / f"pr-{number}.json"


def tool_states(findings, timings):
    """Each tool's state: ran, partial (Semgrep could not finish some files), failed, missing, or skipped (nothing of
    its kind changed)."""
    states = {name: "ran" if name in timings else "skipped" for name in INSTALL}
    for f in findings:
        if f["tool"] in INSTALL and f["rule"] in ("missing", "error"):
            states[f["tool"]] = "missing" if f["rule"] == "missing" else "failed" if f["where"] == "-" else "partial"
    return states


def scan_result(number, head, base, branch, config_ref, findings, timings, code):
    """The machine-readable result of a pull request's scan. A key the workflow checks, each from git itself: the
    configs' base commit against its branch on GitHub now (a stale base), and this script's blob against dev's copy (a scan
    that didn't run dev's script)."""
    live = git("ls-remote", "origin", f"refs/heads/{branch}").split()
    return {
        "pr": int(number), "head": head, "merge_base": base, "base_branch": branch,
        "base_commit": config_ref, "base_live": live[0] if live else "",
        "script": git("hash-object", __file__).strip(),
        "script_at_dev": git("rev-parse", "origin/dev:tools/security-scan.py").strip(),
        "tools": tool_states(findings, timings), "exit": code,
        "findings": [{"id": f"S{i}", **{k: f[k] for k in ("tool", "level", "where", "rule", "message")}}
                     for i, f in enumerate(findings, 1)],
    }


def write_result(path, result):
    """Canonical JSON (sorted keys, no spaces, ASCII only), so the workflow can compare its hash with the file's. Written
    to a file of this run's own and moved into place, so two scans of the same PR never write into each other's file:
    the last to finish leaves its whole result."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", dir=path.parent, prefix=f"{path.stem}.", suffix=".partial", delete=False) as partial:
        partial.write(json.dumps(result, sort_keys=True, separators=(",", ":"), ensure_ascii=True))
    Path(partial.name).replace(path)


def option(args, name):
    return args[args.index(name) + 1] if name in args else None


def main(args):
    result = None
    if args and args[0].isdigit():
        result = result_path(args[0])
        result.unlink(missing_ok=True)
        base, head, branch, config_ref = pull_request(args[0], option(args, "--head"))
        honour_markers = False
    elif option(args, "--base") and option(args, "--head"):
        config_ref, head = git("rev-parse", option(args, "--base")).strip(), git("rev-parse", option(args, "--head")).strip()
        # From where the change left its base, so a base that moved on since doesn't count as the change's.
        base = git("merge-base", config_ref, head).strip()
        honour_markers = True
    else:
        print(__doc__)
        return 2
    # A PR's configs always come from its base: the result file records the base commit as where they came from.
    config = config_ref if result else option(args, "--config-ref") or config_ref
    findings, timings, files = scan(base, head, honour_markers, config)
    code = 2 if any(f["level"] == HIGH for f in findings) else 1 if findings else 0
    text = summary(findings, timings, files, base, head)
    print(text)
    if path := option(args, "--summary"):
        Path(path).write_text(text)
    if path := option(args, "--sarif"):
        Path(path).write_text(json.dumps(sarif(findings), indent=1))
    if result:
        write_result(result, scan_result(args[0], head, base, branch, config_ref, findings, timings, code))
        print(f"result: {result}")
    return code


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Exception:  # noqa: BLE001 # any crash: Python would exit 1, which here means "warnings only".
        traceback.print_exc()
        sys.exit(3)
