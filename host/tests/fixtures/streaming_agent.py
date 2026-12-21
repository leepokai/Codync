"""ACP agent that answers each prompt in pieces 0.2 s apart, as Claude Code and Antigravity stream theirs: long enough
that the host saves the reply several times before it ends."""

import json
import sys
import time


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None or rid is None:
        continue
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method in ("session/new", "session/load"):
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        for piece in ["One ", "two ", "three ", "four ", "five."]:
            update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": piece}}
            send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
            time.sleep(0.2)
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    else:
        send({"id": rid, "result": {}})
