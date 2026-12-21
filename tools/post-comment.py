"""Post a comment to the author of an issue or pull request, once, and close it when asked.

python3 tools/post-comment.py <issue|pr> <number> --kind KIND --checked-at TIME --body FILE
    [--sha256 HASH] [--head SHA] [--request-changes] [--fixed-by PR] [--close completed|not-planned]

Nobody reads a comment before it is posted (docs/guides/issue-pr-review.md#comments-to-authors), so this checks what a
script can. It prints one JSON line {status, url, closed, detail}:
  posted   the comment is up (exit 0)
  already  an earlier run posted it, or another session answered and closed the item: nothing new is posted (exit 0)
  changed  someone wrote since --checked-at, or the head isn't --head: nothing is posted or closed, read it first (exit 4)
  refused  the text or the claim fails a check: a secret, a path of this computer, another text than --sha256, a
           --fixed-by pull request that isn't merged into dev (exit 1)
  failed   GitHub refused a call; run it again, which never posts twice (exit 1)

--kind names what the comment is for (merged, reply, not-planned, ...): with the pull request or head it is about, it goes in
a hidden first line, and a comment of ours with that line is posted again only once someone else has written after it.
"""

import argparse
import contextlib
import fcntl
import hashlib
import importlib.util
import json
import pathlib
import re
import subprocess
import sys

sys.dont_write_bytecode = True
REPO = "leepokai/Codync"
LOCAL_PATH = re.compile(r"/Users/\w|/home/\w|[A-Za-z]:\\Users\\")
# ponytail: one lock per computer; runs on two computers at once can still both post.
LOCKS = pathlib.Path.home() / ".cache" / "codync-post-comment"
# ponytail: the newest 100 comments, reviews and review threads (50 comments each); a marker or an edit older than that
# many is missed, page back if a thread gets there.
QUERY = """query($n: Int!) { viewer { login } repository(owner: "leepokai", name: "Codync") { issueOrPullRequest(number: $n) {
  __typename
  ... on Issue { state lastEditedAt editor { login } comments(last: 100) { nodes { ...c } }
    timelineItems(last: 50, itemTypes: [REOPENED_EVENT, RENAMED_TITLE_EVENT]) { nodes { ...r ...t } } }
  ... on PullRequest { state headRefOid lastEditedAt editor { login } comments(last: 100) { nodes { ...c } }
    reviews(last: 100) { nodes { author { __typename login } createdAt lastEditedAt url body } }
    reviewThreads(last: 100) { nodes { comments(last: 50) { nodes { author { __typename login } createdAt lastEditedAt } } } }
    timelineItems(last: 50, itemTypes: [REOPENED_EVENT, RENAMED_TITLE_EVENT]) { nodes { ...r ...t } } }
} } }
fragment c on IssueComment { author { __typename login } createdAt lastEditedAt url body }
fragment r on ReopenedEvent { createdAt actor { __typename login } }
fragment t on RenamedTitleEvent { createdAt actor { __typename login } }"""


def load_validation():
    spec = importlib.util.spec_from_file_location("validation", pathlib.Path(__file__).with_name("pr-validation.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def gh(*args, data=None):
    out = subprocess.run(["gh", *args], check=True, capture_output=True, text=True, timeout=60,
                         input=None if data is None else json.dumps(data)).stdout
    return json.loads(out) if out.strip().startswith(("{", "[")) else out


def text_problem(text, sha256=None):
    """Why this text can't be posted, or None."""
    if not text:
        return "the comment is empty"
    if sha256 and hashlib.sha256(text.encode()).hexdigest() != sha256:
        return "the text is not the one that was written (--sha256)"
    secrets = load_validation().secrets
    found = [kind for line in text.splitlines() for kind in secrets(line)]
    if found:
        return f"it holds a secret ({', '.join(found)})"
    if LOCAL_PATH.search(text):
        return "it holds a path of this computer"
    return None


@contextlib.contextmanager
def one_at_a_time(number):
    """Another run on this item waits here until the first has posted, so it finds that comment."""
    LOCKS.mkdir(parents=True, exist_ok=True)
    with open(LOCKS / f"{number}.lock", "w") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        yield


def decide(viewer, item, marker, checked_at, head=None, close=False):
    """(what to do: post, already or changed, the link of our comment when there is one, why)."""
    written = item["comments"]["nodes"] + item.get("reviews", {}).get("nodes", [])
    inline = [c for t in item.get("reviewThreads", {}).get("nodes", []) for c in t["comments"]["nodes"]]
    mine = [c for c in written if (c["author"] or {}).get("login") == viewer]

    def someone_else(who):
        return who is None or (who["login"] != viewer and who.get("__typename") != "Bot")

    times = [max(c["createdAt"], c["lastEditedAt"] or "") for c in written + inline if someone_else(c["author"])]
    times += [e["createdAt"] for e in item["timelineItems"]["nodes"] if someone_else(e["actor"])]
    if item["lastEditedAt"] and someone_else(item["editor"]):
        times.append(item["lastEditedAt"])
    latest = max(times, default="")
    ours = max((c for c in mine if c["body"].startswith(marker)), key=lambda c: c["createdAt"], default=None)
    unread = None
    if latest >= checked_at:
        unread = f"someone wrote at {latest}, after the check of {checked_at}"
    elif head and item["headRefOid"] != head:
        unread = f"the head is {item['headRefOid']}, not {head}"
    # Our comment is up, but a close that is still to do needs the item as it was read, like a new comment.
    closing = close and item["state"] == "OPEN"
    if ours and latest <= ours["createdAt"] and not (closing and unread):
        return "already", ours["url"], "posted by an earlier run"
    # Another session, or the maintainer, answered by hand and closed it after this check started.
    by_hand = max(mine, key=lambda c: c["createdAt"], default=None)
    if item["state"] == "CLOSED" and by_hand and by_hand["createdAt"] >= max(checked_at, latest):
        return "already", by_hand["url"], "answered and closed since the check"
    if unread:
        return "changed", ours and ours["url"], unread
    return "post", None, ""


def run(a, text, call=gh):
    problem = text_problem(text, a.sha256)
    if problem:
        return {"status": "refused", "detail": problem}
    if a.fixed_by:
        fix = call("pr", "view", str(a.fixed_by), "--repo", REPO, "--json", "state,baseRefName")
        if fix["state"] != "MERGED" or fix["baseRefName"] != "dev":
            return {"status": "refused", "detail": f"#{a.fixed_by} is {fix['state']} into {fix['baseRefName']}, not merged into dev"}
    with one_at_a_time(a.number):
        return settle(a, text, call)


def settle(a, text, call):
    """Read the item, then post and close what is still to do."""
    data = call("api", "graphql", "-f", f"query={QUERY}", "-F", f"n={a.number}")["data"]
    item = data["repository"]["issueOrPullRequest"]
    if item["__typename"] != {"issue": "Issue", "pr": "PullRequest"}[a.item]:
        return {"status": "refused", "detail": f"#{a.number} is a {item['__typename']}"}
    about = f" #{a.fixed_by}" if a.fixed_by else f" {a.head}" if a.request_changes else ""
    marker = f"<!-- codync-comment: {a.kind}{about} -->"
    todo, url, why = decide(data["viewer"]["login"], item, marker, a.checked_at, a.head, bool(a.close))
    if todo == "changed":
        return {"status": "changed", "url": url, "detail": why}
    if todo == "post":
        body = {"body": f"{marker}\n{text}"}
        if a.request_changes:
            path, body = f"pulls/{a.number}/reviews", {**body, "event": "REQUEST_CHANGES", "commit_id": a.head}
        else:
            path = f"issues/{a.number}/comments"
        url = call("api", f"repos/{REPO}/{path}", "--input", "-", data=body)["html_url"]
    result = {"status": "already" if todo == "already" else "posted", "url": url, "detail": why}
    if a.close and item["state"] == "OPEN":
        reason = ["--reason", a.close.replace("-", " ")] if a.item == "issue" else []
        try:
            call(a.item, "close", str(a.number), "--repo", REPO, *reason)
        except subprocess.SubprocessError as e:
            return {**result, "status": "failed", "closed": False, "detail": f"posted, but not closed: {error(e)}"}
    return {**result, "closed": bool(a.close) or item["state"] != "OPEN"}


def error(e):
    return (getattr(e, "stderr", None) or str(e)).strip()


def matching(pattern):
    def check(value):
        if not re.fullmatch(pattern, value):
            raise argparse.ArgumentTypeError(f"{value!r} doesn't match {pattern}")
        return value
    return check


def arguments(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("item", choices=["issue", "pr"])
    p.add_argument("number", type=int)
    p.add_argument("--kind", required=True, type=matching(r"[a-z][a-z-]*"))
    p.add_argument("--checked-at", required=True, type=matching(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ"),
                   help="when you started reading the thread (date -u +%%Y-%%m-%%dT%%H:%%M:%%SZ)")
    p.add_argument("--body", required=True, type=pathlib.Path)
    p.add_argument("--sha256")
    p.add_argument("--head", type=matching(r"[0-9a-f]{40}"))
    p.add_argument("--request-changes", action="store_true")
    p.add_argument("--fixed-by", type=int)
    p.add_argument("--close", choices=["completed", "not-planned"])
    a = p.parse_args(argv)
    if (a.head or a.request_changes) and a.item != "pr":
        p.error("--head and --request-changes are for a pull request")
    if a.request_changes and not a.head:
        p.error("--request-changes needs --head, the commit that was read")
    return a


def main():
    a = arguments()
    try:
        result = run(a, a.body.read_text(encoding="utf-8").strip())
    except subprocess.SubprocessError as e:
        result = {"status": "failed", "detail": error(e)}
    print(json.dumps(result))
    sys.exit({"posted": 0, "already": 0, "changed": 4}.get(result["status"], 1))


if __name__ == "__main__":
    main()
