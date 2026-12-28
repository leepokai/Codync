#!/usr/bin/env python3
"""Claude Code on `stream-json`, as Codync's adapter drives it, replaying what a real one wrote.

`FAKE_CLAUDE_LINES` names a capture (real ones in `host/crates/agent/src/native/fixtures/`, cut or made by hand in
`host/tests/fixtures/`): each user message gets its lines, with the capture's message uuid swapped for the one sent,
so the adapter reads its echo; `FAKE_CLAUDE_FIRST=<n>`: only its first `n` lines, and `FAKE_CLAUDE_EXIT`: it exits
after them, as a Claude Code that died; `FAKE_CLAUDE_HOOK_DROP`: user messages get no lines (the `UserPromptSubmit`
hooks still run), and an `interrupt` with `cancel_queued` drops them unechoed and writes the capture's first `result`;
`FAKE_CLAUDE_QUEUED_DROP`: user messages get no lines (still queued), and an `interrupt` with `cancel_queued` answers
that it cancelled them, with no `result`; `FAKE_CLAUDE_INTERRUPTED`: an `interrupt` writes the capture's first `result`,
as the end of the turn it stopped. `claude auth status` says signed out. Every other control request is
answered with an empty success.
"""

import json
import os
import sys
import time

CAPTURED_UUID = "11111111-1111-4111-8111-111111111111"

if "auth" in sys.argv[1:]:
    print(json.dumps({"loggedIn": False}))
    sys.exit(0)

with open(os.environ["FAKE_CLAUDE_LINES"], encoding="utf-8") as f:
    LINES = f.read().splitlines()[:int(os.environ.get("FAKE_CLAUDE_FIRST", "0")) or None]


def write(line):
    sys.stdout.write(line + "\n")
    sys.stdout.flush()


queued = []
for raw in sys.stdin:
    message = json.loads(raw)
    if message.get("type") == "control_request":
        request = message.get("request", {})
        answer = {}
        if "FAKE_CLAUDE_QUEUED_DROP" in os.environ and request.get("subtype") == "interrupt" and request.get("cancel_queued"):
            answer = {"still_queued": [], "cancelled": queued}
            queued = []
        response = {"subtype": "success", "request_id": message["request_id"], "response": answer}
        write(json.dumps({"type": "control_response", "response": response}))
        stops = "FAKE_CLAUDE_HOOK_DROP" in os.environ and request.get("cancel_queued")
        if request.get("subtype") == "interrupt" and (stops or "FAKE_CLAUDE_INTERRUPTED" in os.environ):
            write(next(line for line in LINES if json.loads(line).get("type") == "result"))
    elif message.get("type") == "user" and "FAKE_CLAUDE_QUEUED_DROP" in os.environ:
        queued.append(message["uuid"])
    elif message.get("type") == "user" and "FAKE_CLAUDE_HOOK_DROP" not in os.environ:
        for line in LINES:
            write(line.replace(CAPTURED_UUID, message["uuid"]))
            time.sleep(0.01)
        if "FAKE_CLAUDE_EXIT" in os.environ:
            sys.exit(1)
