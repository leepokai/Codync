"""ACP agent that breaks while it idles, like Claude's adapter run from an npx cache that was cleared under it: the
first session/new in a process works, and every later one fails with the adapter's internal error. A fresh process
works again. Replies name the process, so a test can tell a restarted agent from the kept one."""

import json
import os
import sys

BROKEN = {"code": -32603, "message": "Internal error (Claude Code native binary not found at claude.exe)"}
opened = 0


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params") or {}
    if "id" not in message or method is None:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method == "session/new":
        opened += 1
        if opened > 1:
            send({"id": message["id"], "error": BROKEN})
        else:
            send({"id": message["id"], "result": {"sessionId": f"s{os.getpid()}"}})
    elif method == "session/load":
        send({"id": message["id"], "result": {}})
    elif method == "session/prompt":
        update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"pong {os.getpid()}"}}
        send({"method": "session/update", "params": {"sessionId": params["sessionId"], "update": update}})
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
