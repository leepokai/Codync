"""ACP agent that sends `tool_call` twice for one call, as WorkBuddy does: once as its arguments start to stream, once when
they are whole. It then uses the same id for another call, after the first one ended. Asked with `HOLD-TURN`, it stays
on the turn a few seconds after its calls, so the working line's steps can be read (apps/desktop/e2e/repeated-tool-call.spec.ts)."""

import json
import sys
import time


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def update(value):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": value}})


def text(words):
    return {"type": "text", "text": words}


for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if "id" not in message or method is None:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": message["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        call = {"sessionUpdate": "tool_call", "toolCallId": "t1", "kind": "execute"}
        update({**call, "title": "Bash", "status": "in_progress", "rawInput": {}})
        update({**call, "title": "printf beta", "status": "in_progress", "rawInput": {"command": "printf beta"}})
        output = [{"type": "content", "content": text("beta")}]
        update({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "content": output})
        update({**call, "title": "printf gamma", "status": "completed"})
        if "HOLD-TURN" in json.dumps(message["params"]["prompt"]):
            time.sleep(6)
        update({"sessionUpdate": "agent_message_chunk", "content": text("done")})
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
