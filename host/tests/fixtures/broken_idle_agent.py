"""ACP agent whose state breaks while it sits idle, like one whose files vanished under it: its first session opens
and answers, and every later session/new in the same process fails with an uncategorized internal error. A new
process works again. Each start appends a line to `starts` in its folder."""

import json
import sys

BROKEN = {"code": -32603, "message": "Internal error: ENOENT: no such file or directory"}
opened = 0

with open("starts", "a", encoding="utf-8") as starts:
    starts.write("started\n")


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def say(sid, text):
    update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
    send({"method": "session/update", "params": {"sessionId": sid, "update": update}})


for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params") or {}
    if "id" not in message or method is None:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        opened += 1
        if opened > 1:
            send({"id": message["id"], "error": BROKEN})
        else:
            send({"id": message["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        say(params["sessionId"], "pong")
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
