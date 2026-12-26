"""A disposable Codync host as the evaluation tools drive it (tools/memory-eval, tools/conversation-eval).

Start one of its own, never the one you use, since the tools create and delete bots:
    CODYNC_HOME=/tmp/eval-home host/target/debug/codync-host serve --port 19555
"""
import json
import re
import time
import urllib.error
import urllib.request
from http.client import HTTPException
from itertools import islice
from pathlib import Path

# A bot that has nothing but what the evaluation tells it.
BARE = {"connectors": [], "skills": [], "notify": False, "mode": "auto", "sharedMemory": False,
        "rememberPerson": False}
COLOUR = re.compile(r"\x1b\[[0-9;]*m")
TURN = re.compile(r"(\S+Z).*turn usage bot=(\S+) session=\"?([^\"\s]+)")
READ = re.compile(r"cached_read=(\d+) cached_write=(\d+) input=(\d+)")


class StillWaiting(Exception):
    """What was waited for never came: the agents' doing, where a host that can't be asked is a RuntimeError."""


class Host:
    def __init__(self, home, port):
        self.home = Path(home)
        self.root = f"http://127.0.0.1:{port}"
        self.token = (self.home / "token").read_text().strip()

    def _open(self, path, body=None, timeout=300):
        data = None if body is None else json.dumps(body).encode()
        headers = {"Authorization": f"Bearer {self.token}", "content-type": "application/json"}
        return urllib.request.urlopen(urllib.request.Request(self.root + path, data=data, headers=headers), timeout=timeout)

    def call(self, method, body, timeout=300):
        try:
            return json.loads(self._open(f"/api/{method}", body, timeout).read().decode())
        except urllib.error.HTTPError as e:
            raise RuntimeError(f"{method}: {e.read().decode()}") from e
        except (OSError, HTTPException) as e:
            raise RuntimeError(f"{method}: {e}") from e

    def history(self, chat, limit=200):
        """The newest entries of a chat, a conversation or a thread, oldest first."""
        return self.call("history", {"botId": chat, "limit": limit})["entries"]

    def finals(self, bot):
        return [e for e in self.history(bot) if e["kind"] == "agent" and e["data"].get("final")]

    def send(self, bot, message):
        """Sends a message (text, or {text, pasted}; with a `taskId`, to that task's thread) without waiting for a reply."""
        body = message if isinstance(message, dict) else {"text": message}
        self.call("send", {"botId": bot, "clientNonce": f"eval-{time.time_ns()}", **body})

    def say(self, bot, message, wait=300):
        """Sends a message and returns the bot's reply."""
        before = len(self.finals(bot))
        self.send(bot, message)
        until(lambda: len(self.finals(bot)) > before, wait, f"no reply to {str(message)[:40]!r}")
        return self.finals(bot)[-1]["data"].get("text", "")

    def snapshot(self):
        """Every bot, group, conversation and side session with its state now, by id: what an app reads as it connects."""
        try:
            with self._open("/events?since=0&client=eval") as stream:
                events = (json.loads(line[5:]) for line in stream if line.startswith(b"data:"))
                missed = islice(events, next(events)["catchUp"])  # the first, hello, says how many tell of the past
                return {event["bot"]["id"]: event["bot"] for event in missed if event["type"] == "bot"}
        except (OSError, HTTPException) as e:
            raise RuntimeError(f"events: {e}") from e

    def settle(self, bots, wait=900, calm=10):
        """Waits until none of `bots` (ids) works or waits for the user any more, in its chat, its threads or a talk with
        another, for `calm` seconds on end: what one says starts the next one's turn a moment later."""
        busy, last = ("working", "needsYou"), [time.time()]

        def quiet():
            rows = self.snapshot()
            for row in (rows.get(bot, {}) for bot in bots):
                at = [row.get("status"), (row.get("outside") or {}).get("status")]
                at += [chat.get("status") for chat in row.get("groupChats") or []]
                if any(status in busy for status in at):
                    last[0] = time.time()
            return time.time() - last[0] > calm

        until(quiet, wait, "still at work", every=2)


def turns(log, start=0):
    """The turns a host's output `log` tells of from byte `start` on: when each ended, whose it was, in which session."""
    with open(log, errors="replace") as lines:
        lines.seek(start)
        for line in lines:
            if found := TURN.match(COLOUR.sub("", line)):
                yield found.groups()


def read(log, start, whose):
    """What the turns after byte `start` read, of the bots `whose` accepts: tokens from the cache, written to it, plain."""
    total = [0, 0, 0]
    with open(log, errors="replace") as lines:
        lines.seek(start)
        for line in lines:
            line = COLOUR.sub("", line)
            if (turn := TURN.match(line)) and whose(turn.group(2)) and (found := READ.search(line)):
                total = [a + int(b) for a, b in zip(total, found.groups())]
    return total


def until(done, wait, what, every=1):
    """Waits until `done()` is true, at most `wait` seconds."""
    deadline = time.time() + wait
    while not done():
        if time.time() > deadline:
            raise StillWaiting(what)
        time.sleep(every)
