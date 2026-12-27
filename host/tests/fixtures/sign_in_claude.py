#!/usr/bin/env python3
"""Claude Code as far as its sign-in goes, on a home of the test's own.

Its login is `.credentials.json` in `$CLAUDE_CONFIG_DIR`, else in `~/.claude`: `auth status` says signed in while that file is there, whatever it holds, as a
real one does with a revoked token. A prompt is refused for auth without a login, or with the one `~/revoked` holds too;
any other login answers it. Each start adds its arguments to `~/claude.log`.
"""

import json
import os
import sys

HOME = os.path.expanduser("~")
LOGIN = os.path.join(os.environ.get("CLAUDE_CONFIG_DIR") or ".claude", ".credentials.json")


def read(name):
    try:
        with open(os.path.join(HOME, name), encoding="utf-8") as file:
            return file.read()
    except FileNotFoundError:
        return None


def write(line):
    print(json.dumps(line), flush=True)


with open(os.path.join(HOME, "claude.log"), "a", encoding="utf-8") as log:
    log.write(" ".join(sys.argv[1:3]) + "\n")

if "auth" in sys.argv[1:]:
    write({"loggedIn": read(LOGIN) is not None})
    sys.exit(0)

for raw in sys.stdin:
    message = json.loads(raw)
    if message.get("type") == "control_request":
        response = {"subtype": "success", "request_id": message["request_id"], "response": {}}
        write({"type": "control_response", "response": response})
    elif message.get("type") == "user":
        login = read(LOGIN)
        refused = login is None or login == read("revoked")
        text = "Please run /login · API Error: 401 OAuth token has been revoked" if refused else "claude answered"
        write({**message, "isReplay": True})
        reply = {"id": "msg_1", "type": "message", "role": "assistant", "content": [{"type": "text", "text": text}]}
        write({"type": "assistant", "message": reply, "parent_tool_use_id": None,
               **({"error": "authentication_failed"} if refused else {})})
        write({"type": "result", "subtype": "success", "is_error": refused, "result": text, "stop_reason": "end_turn",
               "usage": {"input_tokens": 1, "output_tokens": 1}})
