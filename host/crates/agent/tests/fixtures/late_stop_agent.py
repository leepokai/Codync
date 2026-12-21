"""Stands in for Kilo's early stop (docs/upstream-agents/kilo.md). `held`: it takes a prompt, and a cancel leaves it
unanswered; `answers`: the cancel ends it; `untaken`: it is held and the session never shows it was taken. `got` answers
every method received."""

import json
import sys
import time
from datetime import datetime, timezone

mode = sys.argv[1]
got = []
updated = "2020-01-01T00:00:00.000Z"
prompt = None


def answer(identifier, result):
    print(json.dumps({"jsonrpc": "2.0", "id": identifier, "result": result}), flush=True)


for line in sys.stdin:
    message = json.loads(line)
    method = message["method"]
    got.append(method)
    if method == "session/prompt":
        prompt = message["id"]
        if mode != "untaken":
            # Python before 3.13 reads Windows' clock up to 20 ms behind the host, which Kilo's runtime doesn't.
            time.sleep(0.05)
            # A millisecond is as fine as Kilo tells it.
            updated = datetime.now(timezone.utc).isoformat(timespec="milliseconds")
    elif method == "session/cancel":
        if mode == "answers":
            answer(prompt, {"stopReason": "cancelled", "by": "agent"})
    elif method == "session/list":
        answer(message["id"], {"sessions": [{"sessionId": "s1", "cwd": "/w", "updatedAt": updated}]})
    elif method == "got":
        answer(message["id"], got)
    else:
        answer(message["id"], {"sessionId": "s1"})
