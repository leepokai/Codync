#!/usr/bin/env python3
"""Deploy a release's Cloudflare Workers to production, the same steps every time, rolling back what breaks.

python3 tools/release-deploy.py cloud --pr N --sha SHA [--dir WORKTREE] [--dry-run]
python3 tools/release-deploy.py relay|discord --merge-commit SHA [--dir WORKTREE] [--dry-run]

cloud runs before the release PR merges (the merge tags the release and hosts update themselves within minutes, so
a host must never meet an older cloud): it rechecks the gate on the PR (tools/pr-gate.py: the head is still SHA, CI
passed, Greptile scored SHA 4/5 or more, every reviewer finding handled; nothing is approved), checks merging main leaves cloud/ as SHA has it,
probes every route in cloud/src/index.ts on the live Worker, applies the pending D1 migrations (restore point
first), notes the live version, runs `npm run deploy:main` from SHA, and probes again: a new route must answer
(401 without credentials, not the router's own 404) and an old one as before. relay and discord run after the
merge, only when the merge commit changed them, from origin/main, with their fixed check. A deploy whose checks fail
is rolled back to the version noted before it. Migrations are never rolled back: they are additive.

--dry-run changes nothing: it prints the plan (the cloud/ diff between the live deploy and SHA, the migrations to
apply, the routes added and removed) and exits as the real run's checks before any change would (0 or 1). It works
without a wrangler login, then from git alone. --dir is the release worktree (default: this checkout); a real run
detaches it at the commit it deploys and refuses when the target's folder has uncommitted changes.

Prints progress on stderr and one JSON object on the last stdout line; its `production` field says what production
went through. Exit 0: deployed, not changed, or (dry run) the plan. 1: refused, production untouched (gate not
ready, head moved, merge would change cloud/, a route it can't probe, dirty tree, wrangler not signed in, npm ci
failed). 2: failed with the live Worker unchanged (a migration or the deploy failed; migrations that applied stay).
3: rolled back (the new version failed its checks; the noted version is live again and passes them). 4: broken,
needs a person now (the rollback or its checks failed). 64: bad arguments.
"""

from __future__ import annotations

import argparse
import http.client
import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from collections.abc import Callable, Mapping
from dataclasses import dataclass

sys.dont_write_bytecode = True

OK, REFUSED, FAILED, ROLLED_BACK, BROKEN, USAGE = 0, 1, 2, 3, 4, 64
# An error nothing expected maps to what production had been through when it happened.
UNEXPECTED = {"untouched": "refused", "migrated": "failed", "deployed": "rollback_failed"}
STATUS_EXIT = {"deployed": OK, "not_changed": OK, "planned": OK, "refused": REFUSED, "failed": FAILED,
               "rolled_back": ROLLED_BACK, "rollback_failed": BROKEN}
SHA = re.compile(r"^[0-9a-f]{40}$")
# Each deploy names its commit in the version message, so the next run (and a dry run) can diff from what is live.
MESSAGE = "release {sha}"
LIVE_SHA = re.compile(r"\brelease ([0-9a-f]{40})\b")

# (status, headers, body) -> what is wrong with the answer, or None.
Check = Callable[[int, Mapping[str, str], bytes], "str | None"]


def health(status, _headers, body):
    return None if status == 200 and b'"ok":true' in body.replace(b" ", b"") else f"{status} {body[:80]!r}"


def discord_authorize(status, headers, _body):
    where = headers.get("Location", "")
    return None if status == 302 and where.startswith("https://discord.com/oauth2/authorize") else f"{status} {where}"


@dataclass(frozen=True)
class Target:
    dir: str
    deploy: str
    origin: str
    pre_merge: bool  # deploys the gated PR head before the merge (else origin/main after it)
    checks: tuple[tuple[str, str, Check], ...]  # (method, path, check): its fixed probes
    routes_file: str | None = None  # its routes table: every route in it is probed
    d1: str | None = None  # its D1 database; migrations in <dir>/migrations/


TARGETS = {
    "cloud": Target("cloud", "deploy:main", "https://api.codync.dev", pre_merge=True,
                    checks=(("GET", "/v1/health", health),), routes_file="cloud/src/index.ts", d1="codync"),
    "relay": Target("relay", "deploy", "https://push.codync.dev", pre_merge=False, checks=(("GET", "/health", health),)),
    "discord": Target("discord", "deploy", "https://discord.codync.dev", pre_merge=False,
                      checks=(("GET", "/", discord_authorize),)),
}


class Stop(Exception):
    def __init__(self, status, detail):
        super().__init__(detail)
        self.status, self.detail = status, detail


def log(msg):
    print(msg, file=sys.stderr, flush=True)


# A git hook's GIT_DIR and friends would point every git call at another repository than --dir's.
GIT_REPO_ENV = ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY",
                "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_PREFIX")
BASE_ENV = {k: v for k, v in os.environ.items() if k not in GIT_REPO_ENV}


def run(cmd, cwd, env=None, ok=(0,)):
    log("$ " + " ".join(cmd))
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env={**BASE_ENV, **(env or {})})
    if p.stderr.strip():
        log(p.stderr.strip())
    if p.returncode not in ok:
        raise subprocess.CalledProcessError(p.returncode, cmd, p.stdout, p.stderr)
    return p


def git(root, *args, ok=(0,)):
    return run(["git", *args], root, ok=ok)


def wrangler(cwd, *args):
    # CI=1: wrangler skips its confirmation prompts (migrations apply), as it does in any non-interactive run.
    return run(["npx", "--no-install", "wrangler", *args], cwd, env={"CI": "1"}).stdout


def tail(e):
    """The end of a failed command's stderr, else the error itself."""
    stderr = e.stderr if isinstance(e, subprocess.CalledProcessError) else None
    return stderr.strip()[-300:] if stderr else repr(e)


def json_out(text):
    """wrangler's --json output; a banner line before it is skipped."""
    start = min((i for i in (text.find("{"), text.find("[")) if i >= 0), default=-1)
    if start < 0:
        raise ValueError("no JSON in wrangler's output")
    return json.loads(text[start:])


# ---- cloud routes ----------------------------------------------------------------------------------------------

ROUTE = re.compile(r'\[\s*"(GET|POST|PUT|PATCH|DELETE|OPTIONS)",\s*(?:/(.+?)/|new RegExp\(`(.+?)`\)),')
ID = "([A-Za-z0-9_-]{1,64})"
# cloud/src/index.ts answers a path no route matches with this message, so a handler's own 404 isn't taken for it.
NO_ROUTE = b"no such route"


def routes(index_ts):
    """[(method, pattern source)] from cloud/src/index.ts's routes table, in order."""
    return [(m[1], m[2] if m[2] is not None else m[3]) for m in ROUTE.finditer(index_ts)]


def probe_path(source):
    """A concrete path the route's pattern matches (its parameters filled with "probe"), or None."""
    p = source.replace("${ID}", "probe")
    while True:  # optional groups, innermost first, are left out
        q = re.sub(r"\(\?:[^()]*\)\?", "", p)
        if q == p:
            break
        p = q
    p = re.sub(r"\(\?:([^()|]*)(?:\|[^()]*)?\)", r"\1", p)  # an alternation takes its first branch
    p = re.sub(r"\([^()]*\)", "probe", p)
    p = re.sub(r"\[[^\]]*\][+*]", "probe", p)
    p = re.sub(r"\\(.)", r"\1", p).removeprefix("^").removesuffix("$")
    pattern = source.replace("${ID}", ID).replace("\\/", "/")
    try:
        return p if re.fullmatch(pattern, p) else None
    except re.error:
        return None


@dataclass
class Probe:
    method: str
    path: str
    new: bool = False
    check: Check | None = None  # a fixed check; route probes compare with before instead
    before: int | None = None
    after: int | None = None
    problem: str | None = None


def judge(p, status, headers, body):
    """What is wrong with this answer, or None."""
    if p.check:
        return p.check(status, headers, body)
    if status == 0:
        return "no answer"
    if p.new:
        if status == 404 and NO_ROUTE in body:
            return "404: the new route is missing"
        return f"{status}" if status >= 500 else None
    if status >= 500 and (p.before or 0) < 500:
        return f"{status}, was {p.before}"
    if status == 404 and p.before != 404:
        return f"404, was {p.before}"
    return None


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


OPENER = urllib.request.build_opener(NoRedirect)


def fetch(origin, p):
    """(status, headers, body) of an unauthenticated, bodyless request; status 0 when nothing (whole) answered."""
    data = b"" if p.method in ("POST", "PUT", "PATCH") else None
    req = urllib.request.Request(origin + p.path, method=p.method, data=data,
                                 headers={"User-Agent": "codync-release-deploy"})
    try:
        try:
            with OPENER.open(req, timeout=10) as r:
                # Only a fixed check reads the body: a route that streams (GET /mcp) would hold the read open.
                return r.status, r.headers, r.read(4096) if p.check else b""
        except urllib.error.HTTPError as e:
            with e:
                return e.code, e.headers, e.read(4096)
    # Any transport error, while opening or reading either body (timeouts, resets, TLS, a bad status line).
    except (OSError, http.client.HTTPException):
        return 0, {}, b""


def record_before(origin, probes):
    for p in probes:
        p.before = fetch(origin, p)[0]


def verify(origin, probes, settle):
    """Probes until all pass or `settle` seconds pass (a new version takes a moment to reach every edge).
    Returns the problems of the last attempt."""
    deadline = time.monotonic() + settle
    while True:
        problems = []
        for p in probes:
            status, headers, body = fetch(origin, p)
            p.after = status
            p.problem = judge(p, status, headers, body)
            if p.problem:
                problems.append(f"{p.method} {p.path}: {p.problem}")
        if not problems or time.monotonic() >= deadline:
            return problems
        time.sleep(5)


def summary(probes):
    def one(p):
        mark = "new " if p.new else ""
        return f"{mark}{p.method} {p.path} {p.before}->{p.after}" + (f" ({p.problem})" if p.problem else "")
    return "; ".join(one(p) for p in probes)


# ---- the plan --------------------------------------------------------------------------------------------------


@dataclass
class Plan:
    sha: str
    probes: list[Probe]
    pending: list[str]


def live_version(cwd):
    """{id, sha}: the version serving all traffic now, and the commit its message names (None when it names none)."""
    status = json_out(wrangler(cwd, "deployments", "status", "--json"))
    version = max(status["versions"], key=lambda v: v.get("percentage", 0))["version_id"]
    view = json_out(wrangler(cwd, "versions", "view", version, "--json"))
    m = LIVE_SHA.search((view.get("annotations") or {}).get("workers/message") or "")
    return {"id": version, "sha": m[1] if m else None}


def load_gate():
    spec = importlib.util.spec_from_file_location("pr_gate", pathlib.Path(__file__).with_name("pr-gate.py"))
    gate = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(gate)
    return gate


def check_gate(pr, sha, tries=7):
    """The gate as tools/pr-gate.py decides it, without its approvals; a gate not yet settled (GitHub recomputing
    mergeable) is read again for up to a minute."""
    gate = load_gate()
    for attempt in range(tries):
        try:
            s = gate.state(pr, None)  # no expected head: pr-gate approves nothing
        except subprocess.CalledProcessError as e:
            raise Stop("refused", f"reading PR #{pr}'s gate failed: {(e.stderr or str(e)).strip()}") from e
        if s["ready"] or s["settled"] or s["head"] != sha or attempt == tries - 1:
            break
        time.sleep(10)
    if s["head"] != sha:
        raise Stop("refused", f"PR #{pr}'s head moved to {s['head']}, not the gated {sha}")
    if not s["ready"]:
        g = s["greptile"]
        raise Stop("refused", f"PR #{pr}'s gate does not pass on {sha}: ci {s['ci']} {s['failing']}, mergeable "
                              f"{s['mergeable']}, Greptile {g['score']} (needs {s['min_score']}) on {g['commit']}, "
                              f"{len(s['unhandled'])} unhandled reviewer findings")
    return "passed on " + sha


def merge_keeps(root, sha, folder):
    """Merging origin/main into SHA leaves `folder` as SHA has it (else the deploy would not be what main gets)."""
    tree = git(root, "merge-tree", "--write-tree", "origin/main", sha, ok=(0, 1))
    if tree.returncode:
        raise Stop("refused", f"origin/main does not merge cleanly into {sha}")
    same = git(root, "diff", "--quiet", sha, tree.stdout.split()[0], "--", folder, ok=(0, 1)).returncode == 0
    if not same:
        raise Stop("refused", f"merging origin/main into {sha} changes {folder}/: merge main into the release branch and gate again")


def resolve_commit(a, root, t, result):
    """The commit to deploy: the gated head before the merge, origin/main after it (Stop when the merge left the
    target as it was)."""
    if t.pre_merge:
        result.update(sha=a.sha, pr=a.pr)
        if git(root, "cat-file", "-e", a.sha + "^{commit}", ok=(0, 1, 128)).returncode:
            raise Stop("refused", f"{a.sha} is not a commit in {root}")
        result["gate"] = check_gate(a.pr, a.sha)
        merge_keeps(root, a.sha, t.dir)
        return a.sha
    m = a.merge_commit
    if git(root, "merge-base", "--is-ancestor", m, "origin/main", ok=(0, 1, 128)).returncode:
        raise Stop("refused", f"{m} is not on origin/main")
    changed = git(root, "diff", "--quiet", m + "^1", m, "--", t.dir, ok=(0, 1, 128)).returncode
    if changed not in (0, 1):
        raise Stop("refused", f"cannot diff {m}^1..{m}")
    sha = git(root, "rev-parse", "origin/main").stdout.strip()
    result.update(sha=sha, merge_commit=m)
    if not changed:
        raise Stop("not_changed", f"{m} does not change {t.dir}/")
    return sha


def checkout(root, t, sha, dry_run):
    """A real run deploys exactly SHA: the worktree is detached there with the target's packages installed. A dry run
    leaves the worktree as it is and installs them only when they are missing, to read the live version."""
    cwd = pathlib.Path(root, t.dir)
    if dry_run:
        if not cwd.joinpath("node_modules").exists():
            run(["npm", "ci"], str(cwd), ok=range(256))
        return
    if git(root, "status", "--porcelain", "--", t.dir).stdout.strip():
        raise Stop("refused", f"{t.dir}/ has uncommitted changes in {root}")
    git(root, "checkout", "--quiet", "--detach", sha)
    try:
        run(["npm", "ci"], str(cwd))
    except subprocess.CalledProcessError as e:
        raise Stop("refused", f"npm ci failed in {t.dir}/: {tail(e)}") from e


def read_live(cwd, t, dry_run):
    """The live version, or None when a dry run can't read it (no wrangler login)."""
    try:
        return live_version(cwd)
    except (subprocess.CalledProcessError, ValueError, KeyError) as e:
        if not dry_run:
            raise Stop("refused", f"wrangler cannot read the live {t.dir} Worker (signed in?): {tail(e)}") from e
        return None


def diff_basis(root, t, live, merge_commit):
    """The commit the live version names, when this checkout has it; else what production should run before this
    deploy."""
    named = (live or {}).get("sha")
    if named and not git(root, "cat-file", "-e", named + "^{commit}", ok=(0, 1, 128)).returncode:
        return named
    return "origin/main" if t.pre_merge else merge_commit + "^1"


def route_probes(root, t, sha, basis, fixed, result):
    """A probe for every route in SHA's routes table, new when the basis lacks it; refuses a route it can't probe."""
    head = routes(git(root, "show", f"{sha}:{t.routes_file}").stdout)
    old = routes(git(root, "show", f"{basis}:{t.routes_file}").stdout)
    result["routes"] = {"new": [f"{m} {s}" for m, s in head if (m, s) not in old],
                        "removed": [f"{m} {s}" for m, s in old if (m, s) not in head]}
    unprobed = [f"{m} {s}" for m, s in head if probe_path(s) is None]
    if unprobed:
        raise Stop("refused", f"no probe path for {'; '.join(unprobed)}: teach probe_path its pattern "
                              "(tools/release-deploy-test.py checks the routes table)")
    taken = {(p.method, p.path) for p in fixed}
    probes = [Probe(m, probe_path(s), new=(m, s) not in old) for m, s in head]
    return [p for p in probes if (p.method, p.path) not in taken]


def pending_migrations(root, t, cwd, sha, basis, signed_in):
    """(pending migration files, how that was read)."""
    folder = f"{t.dir}/migrations/"
    files = [f for f in git(root, "ls-tree", "--name-only", sha, folder).stdout.split() if f.endswith(".sql")]
    if signed_in:
        rows = json_out(wrangler(cwd, "d1", "execute", t.d1, "--remote", "--json",
                                 "--command", "SELECT name FROM d1_migrations"))
        applied = {r["name"] for block in rows for r in block.get("results", [])}
        return [n for n in (f.rsplit("/", 1)[1] for f in files) if n not in applied], "production D1"
    before = set(git(root, "ls-tree", "--name-only", basis, folder).stdout.split())
    return [f.rsplit("/", 1)[1] for f in files if f not in before], f"git: added since {basis}"


def plan(a, root, t, result):
    git(root, "fetch", "--quiet", "origin")
    sha = resolve_commit(a, root, t, result)
    checkout(root, t, sha, a.dry_run)
    cwd = str(pathlib.Path(root, t.dir))
    live = read_live(cwd, t, a.dry_run)
    result["previous_version"] = live["id"] if live else None
    basis = result["basis"] = diff_basis(root, t, live, a.merge_commit)
    result["diff"] = git(root, "diff", "--stat", basis, sha, "--", t.dir).stdout.strip() or "no change"
    probes = [Probe(method, path, check=check) for method, path, check in t.checks]
    if t.routes_file:
        probes += route_probes(root, t, sha, basis, probes, result)
    pending = []
    if t.d1:
        pending, result["migrations_from"] = pending_migrations(root, t, cwd, sha, basis, signed_in=live is not None)
    result["migrations_pending"] = pending
    return Plan(sha, probes, pending)


# ---- the deploy ------------------------------------------------------------------------------------------------


def apply_migrations(cwd, t, pending, result):
    result["stage"] = "migrated"
    try:
        info = json_out(wrangler(cwd, "d1", "time-travel", "info", t.d1, "--json"))
        result["restore_point"] = (info[0] if isinstance(info, list) else info).get("bookmark")
        wrangler(cwd, "d1", "migrations", "apply", t.d1, "--remote")
    except (subprocess.CalledProcessError, ValueError, AttributeError, IndexError) as e:
        raise Stop("failed", f"applying migrations failed: {tail(e)}") from e
    result["migrations_applied"] = list(pending)


def roll_back(cwd, origin, probes, problems, new, settle, result):
    previous = result["previous_version"]
    log("checks failed: " + "; ".join(problems))
    try:
        wrangler(cwd, "rollback", previous, "--message", f"release-deploy: {problems[0]}"[:100], "-y")
    except subprocess.CalledProcessError as e:
        raise Stop("rollback_failed", f"{new} failed its checks ({'; '.join(problems)}) and the rollback "
                                      f"to {previous} failed: {tail(e)}") from e
    result["version"] = previous
    still = verify(origin, [p for p in probes if not p.new], settle)
    result["check"] = summary(probes)
    if still:
        return "rollback_failed", f"rolled back to {previous}, which still fails: {'; '.join(still)}"
    return "rolled_back", f"{new} failed its checks ({'; '.join(problems)}); {previous} is live again"


def deploy(root, t, p, result, origin, settle):
    """Applies migrations, deploys and checks; rolls back a version that fails its checks. result["stage"] says what
    production has been through so far, so an unexpected error is still reported for what it left behind."""
    cwd = str(pathlib.Path(root, t.dir))
    record_before(origin, p.probes)
    if p.pending:
        apply_migrations(cwd, t, p.pending, result)
    result["stage"] = "deployed"
    try:
        run(["npm", "run", t.deploy, "--", "--message", MESSAGE.format(sha=p.sha)], cwd)
    except subprocess.CalledProcessError as e:
        raise Stop("failed", f"npm run {t.deploy} failed: {tail(e)}") from e
    try:
        new = live_version(cwd)["id"]
    except Exception as e:
        raise Stop("rollback_failed", f"npm run {t.deploy} ran, but the live version can't be read to check it: "
                                      f"{e!r}; check `npx wrangler deployments status` by hand") from e
    if new == result["previous_version"]:
        raise Stop("failed", f"npm run {t.deploy} left {new} live")
    result["version"] = new
    problems = verify(origin, p.probes, settle)
    result["check"] = summary(p.probes)
    if not problems:
        return "deployed", f"{new} live from {p.sha}"
    return roll_back(cwd, origin, p.probes, problems, new, settle, result)


def production(status, target, result):
    """What production went through, in words a person acts on."""
    applied, pending = result["migrations_applied"], result["migrations_pending"]
    restore = f"restore point {result.get('restore_point')}"
    if applied:
        migrations = f"; migrations {', '.join(applied)} stay applied (additive; {restore})"
    elif result["stage"] == "migrated":
        migrations = f"; some of migrations {', '.join(pending)} may have applied ({restore})"
    else:
        migrations = ""
    previous = result.get("previous_version")
    return {
        "deployed": f"{result.get('version')} is live, replacing {previous}",
        "not_changed": "untouched: nothing to deploy",
        "planned": "untouched (dry run)",
        "refused": "untouched",
        "failed": f"the live {target} Worker is unchanged ({previous})",
        "rolled_back": f"the new version failed its checks and was rolled back: {previous} is live again and passes them",
        "rollback_failed": f"URGENT: {target} may be broken in production now (the rollback to {previous} or its "
                           "checks failed, or the new version could not be read); fix it before anything else",
    }[status] + migrations


class Args(argparse.ArgumentParser):
    def error(self, message):
        self.print_usage(sys.stderr)
        log(message)
        sys.exit(USAGE)


def parse(argv):
    p = Args(description=__doc__.splitlines()[0])
    p.add_argument("target", choices=TARGETS)
    p.add_argument("--pr", type=int)
    p.add_argument("--sha")
    p.add_argument("--merge-commit")
    p.add_argument("--dir", default=".")
    p.add_argument("--dry-run", action="store_true")
    p.add_argument("--origin", help="probe this origin instead of the target's production one (tests, a local Worker)")
    p.add_argument("--settle", type=int, default=90, metavar="SECONDS", help="how long a new version may take to pass")
    a = p.parse_args(argv)
    t = TARGETS[a.target]
    if t.pre_merge and not (a.pr and a.sha and SHA.match(a.sha)):
        p.error(f"{a.target} needs --pr and a full --sha")
    if not t.pre_merge and not (a.merge_commit and SHA.match(a.merge_commit)):
        p.error(f"{a.target} needs a full --merge-commit")
    return a


def main(argv=None):
    a = parse(argv)
    t = TARGETS[a.target]
    origin = (a.origin or t.origin).rstrip("/")
    root = run(["git", "rev-parse", "--show-toplevel"], a.dir).stdout.strip()

    result = {"target": a.target, "mode": "dry_run" if a.dry_run else "deploy", "stage": "untouched",
              "migrations_pending": [], "migrations_applied": []}
    try:
        p = plan(a, root, t, result)
        if a.dry_run:
            live = result["previous_version"] or "the live version (unread: wrangler is not signed in)"
            status, detail = "planned", f"would deploy {p.sha} over {live}"
        else:
            status, detail = deploy(root, t, p, result, origin, a.settle)
    except Stop as e:
        status, detail = e.status, e.detail
    except Exception as e:  # noqa: BLE001 - reported for what production went through, never as a traceback alone
        status = UNEXPECTED[result["stage"]]
        detail = f"unexpected error after production was {result['stage']}: {tail(e)}"
    result.update(status=status, detail=detail, production=production(status, a.target, result))
    print(json.dumps(result))
    return STATUS_EXIT[status]


if __name__ == "__main__":
    sys.exit(main())
