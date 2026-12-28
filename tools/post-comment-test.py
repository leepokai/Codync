"""Self-check for post-comment.py, with a fake GitHub: python3 tools/post-comment-test.py"""

import contextlib
import copy
import hashlib
import importlib.util
import io
import pathlib
import subprocess
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("post", pathlib.Path(__file__).with_name("post-comment.py"))
post = importlib.util.module_from_spec(spec)
spec.loader.exec_module(post)
locks = tempfile.TemporaryDirectory()
post.LOCKS = pathlib.Path(locks.name)

HEAD = "a" * 40
CHECKED = "2026-12-17T10:00:00Z"
at = "2026-12-17T{}:00:00Z".format


class GitHub:
    """One item, changed by the calls the script makes."""

    def __init__(self, kind="Issue", merged="MERGED", base="dev"):
        self.item = {"__typename": kind, "state": "OPEN", "lastEditedAt": None, "editor": None,
                     "comments": {"nodes": []}, "timelineItems": {"nodes": []}}
        if kind == "PullRequest":
            self.item |= {"headRefOid": HEAD, "reviews": {"nodes": []}, "reviewThreads": {"nodes": []}}
        self.fix = {"state": merged, "baseRefName": base}
        self.sent = []
        self.closed = []
        self.hour = 12
        self.fail_close = False
        self.slow = 0

    def write(self, login, hour, body="hi", where="comments", typename="User", edited=None):
        self.item[where]["nodes"].append({"author": login and {"__typename": typename, "login": login}, "createdAt": at(hour),
                                          "lastEditedAt": edited and at(edited), "url": f"url-{hour}", "body": body})

    def __call__(self, *args, data=None):
        if args[:2] == ("pr", "view"):
            return self.fix
        if args[:2] == ("api", "graphql"):
            data = {"viewer": {"login": "leepokai"}, "repository": {"issueOrPullRequest": copy.deepcopy(self.item)}}
            time.sleep(self.slow)
            return {"data": data}
        if args[1] == "close":
            if self.fail_close:
                raise subprocess.CalledProcessError(1, args, stderr="no network")
            self.closed.append(args)
            self.item["state"] = "CLOSED"
            return ""
        self.sent.append((args[1], data))
        self.write("leepokai", self.hour, data["body"], "reviews" if args[1].endswith("reviews") else "comments")
        return {"html_url": f"url-{self.hour}"}


def run(github, *args, text="Thanks, the fix is on dev.", item="issue", kind="merged", checked=CHECKED):
    a = post.arguments([item, "5", "--kind", kind, "--checked-at", checked, "--body", "x", *args])
    return post.run(a, text, github)


# Posted, marked and closed once; the same run again posts nothing and returns the same link.
hub = GitHub()
hub.write("someone", "08")
r = run(hub, "--fixed-by", "900", "--close", "completed")
assert r["status"] == "posted" and r["closed"] and r["url"] == "url-12", r
assert hub.sent[0][1]["body"] == "<!-- codync-comment: merged #900 -->\nThanks, the fix is on dev.", hub.sent
assert hub.closed[0][-2:] == ("--reason", "completed"), hub.closed
r = run(hub, "--fixed-by", "900", "--close", "completed", text="Reworded by a rerun.")
assert r["status"] == "already" and r["url"] == "url-12" and len(hub.sent) == 1 and len(hub.closed) == 1, r

# A close that failed after the comment went up: the rerun only closes.
hub = GitHub()
hub.fail_close = True
r = run(hub, "--close", "not-planned")
assert r["status"] == "failed" and r["url"] == "url-12" and "no network" in r["detail"], r
hub.fail_close = False
r = run(hub, "--close", "not-planned")
assert r["status"] == "already" and r["closed"] and len(hub.sent) == 1 and hub.closed[0][-1] == "not planned", r

# But never an item that changed in between: a pushed commit, or text written before our comment was up.
for change in (
    lambda h: h.item.update(headRefOid="b" * 40),
    lambda h: h.write("someone", 11),
):
    hub = GitHub("PullRequest")
    hub.fail_close = True
    closing = ("--head", HEAD, "--close", "completed")
    assert run(hub, *closing, item="pr", kind="fixed")["status"] == "failed"
    hub.fail_close = False
    change(hub)
    r = run(hub, *closing, item="pr", kind="fixed")
    assert r["status"] == "changed" and r["url"] == "url-12" and len(hub.sent) == 1 and not hub.closed, r
    # With nothing left to close, the comment that is up is just found again.
    assert run(hub, "--head", HEAD, item="pr", kind="fixed")["status"] == "already" and len(hub.sent) == 1

# Two runs at once: the second waits for the first and finds its comment.
hub = GitHub()
hub.slow = 0.2
both = []
runs = [threading.Thread(target=lambda: both.append(run(hub)["status"])) for _ in range(2)]
for t in runs:
    t.start()
for t in runs:
    t.join(10)
assert sorted(both) == ["already", "posted"] and len(hub.sent) == 1, both

# Text nobody checked is never answered over: a new or edited comment, an edited body, a reopening.
for change in (
    lambda h: h.write("someone", 11),
    lambda h: h.write("someone", "08", edited=11),
    lambda h: h.write(None, 11),
    lambda h: h.item.update(lastEditedAt=at(11), editor={"login": "someone"}),
    lambda h: h.item["timelineItems"]["nodes"].append({"createdAt": at(11), "actor": {"__typename": "User", "login": "someone"}}),
):
    hub = GitHub()
    change(hub)
    r = run(hub, "--close", "completed")
    assert r["status"] == "changed" and not hub.sent and not hub.closed, r
# So is an inline review comment, new or edited.
for author, when in (("someone", (11, None)), ("someone", ("08", 11)), ("leepokai", (11, None))):
    hub = GitHub("PullRequest")
    created, edited = when
    hub.item["reviewThreads"]["nodes"].append({"comments": {"nodes": [{
        "author": {"__typename": "User", "login": author}, "createdAt": at(created), "lastEditedAt": edited and at(edited)}]}})
    r = run(hub, "--close", "completed", item="pr")
    assert r["status"] == ("posted" if author == "leepokai" else "changed") and len(hub.closed) == (author == "leepokai"), r
# Our own text, our own edit and a bot's comment are no such text.
hub = GitHub()
hub.write("leepokai", 11)
hub.write("greptile-apps", 11, typename="Bot")
hub.item.update(lastEditedAt=at(11), editor={"login": "leepokai"})
assert run(hub)["status"] == "posted"

# Once they have answered, and that answer was read, the same kind of reply goes out again.
hub = GitHub()
assert run(hub, kind="reply")["status"] == "posted"
hub.write("someone", 13)
assert run(hub, kind="reply")["status"] == "changed"
hub.hour = 15
r = run(hub, kind="reply", checked=at(14))
assert r["status"] == "posted" and len(hub.sent) == 2, r

# The marker counts only in a comment of ours, at its start.
hub = GitHub()
hub.write("someone", "08", "<!-- codync-comment: reply -->\nspoofed")
hub.write("leepokai", "09", "> <!-- codync-comment: reply -->\nquoted")
assert run(hub, kind="reply")["status"] == "posted"

# Another session answered by hand and closed it after the check: nothing is added.
hub = GitHub()
hub.write("leepokai", 11, "Fixed.")
hub.item["state"] = "CLOSED"
r = run(hub, "--close", "completed")
assert r["status"] == "already" and r["url"] == "url-11" and not hub.sent, r

# "Fixed" needs the pull request merged into dev.
for fix in ({"merged": "OPEN"}, {"merged": "CLOSED"}, {"base": "main"}):
    hub = GitHub(**fix)
    r = run(hub, "--fixed-by", "900", "--close", "completed")
    assert r["status"] == "refused" and not hub.sent and not hub.closed, r

# A review asks for changes on the commit that was read, once per commit; a pushed one was never read.
hub = GitHub("PullRequest")
changes = ("--request-changes", "--head", HEAD)
assert run(hub, *changes, item="pr", kind="changes")["status"] == "posted"
path, body = hub.sent[0]
assert path == "repos/leepokai/Codync/pulls/5/reviews" and body["event"] == "REQUEST_CHANGES" and body["commit_id"] == HEAD, hub.sent
assert run(hub, *changes, item="pr", kind="changes")["status"] == "already"
hub.item["headRefOid"] = "b" * 40
assert run(hub, "--head", HEAD, item="pr", kind="reply")["status"] == "changed"
assert run(hub, "--request-changes", "--head", "b" * 40, item="pr", kind="changes")["status"] == "posted"
assert run(hub, "--close", "not-planned", item="pr", kind="not-planned")["closed"] and "--reason" not in hub.closed[0]
assert run(hub)["status"] == "refused", "an issue's comment never lands on a pull request"

# What nobody reads first is checked: the text as written, no secret, no path of this computer.
text = "It’s fixed — thanks"
hub = GitHub()
assert run(hub, "--sha256", "0" * 64, text=text)["status"] == "refused"
assert run(hub, "--sha256", hashlib.sha256(text.encode()).hexdigest(), text=text)["status"] == "posted"
token = "ghp_" + "a1B2c3D4e5F6" * 3
for bad in ("", f"use {token}", "see /Users/someone/x.log"):
    hub = GitHub()
    r = run(hub, text=bad)
    assert r["status"] == "refused" and not hub.sent and token not in str(r), r
for wrong in (["issue", "5", "--request-changes", "--head", HEAD], ["pr", "5", "--request-changes"]):
    try:
        with contextlib.redirect_stderr(io.StringIO()):
            post.arguments([*wrong, "--kind", "changes", "--checked-at", CHECKED, "--body", "x"])
    except SystemExit:
        continue
    raise AssertionError(f"{wrong} is refused")

print("ok")
