"""A scripted ACP agent for the answered requests' lines (apps/desktop/e2e/tool-request-rows.spec.ts,
apps/maestro/tool-request-rows.yaml): a prompt asks for a command it describes, one that fails, one with no words of its
own, and a change, one after another, then says "All done."."""

import json
import sys

CALLS = [
    {"title": "npm test -- --shard 1/2", "kind": "execute", "rawInput": {"command": "npm test -- --shard 1/2", "description": "Run the sample tests", "timeout": 300}},
    {"title": "./tools/upload.sh --target staging", "kind": "execute", "rawInput": {"command": "./tools/upload.sh --target staging", "description": "Upload the sample build"}},
    {"title": "tail -n 80 /srv/harbor-app/logs/relay.log", "kind": "execute", "rawInput": {"command": "tail -n 80 /srv/harbor-app/logs/relay.log"}},
    {"title": "Edit /srv/harbor-app/docs/notes.md", "kind": "edit", "rawInput": {"file_path": "/srv/harbor-app/docs/notes.md"},
     "content": [{"type": "diff", "path": "/srv/harbor-app/docs/notes.md", "oldText": "old line\n", "newText": "new line\nanother line\n"}]},
]
FAILS = 1
OUTPUT = {0: "12 tests passed", FAILS: "error: staging.example.com refused the connection"}
OPTIONS = [
    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
    {"optionId": "no", "name": "Reject", "kind": "reject_once"},
]
turn = {"rid": None, "at": 0}


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def update(value):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": value}})


def ask():
    at = turn["at"]
    if at == len(CALLS):
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "All done."}})
        send({"id": turn["rid"], "result": {"stopReason": "end_turn"}})
        return
    call = {"toolCallId": f"t{at}", **CALLS[at]}
    update({"sessionUpdate": "tool_call", "status": "pending", **call})
    send({"id": 1000 + at, "method": "session/request_permission", "params": {"sessionId": "s1", "toolCall": call, "options": OPTIONS}})


for line in sys.stdin:
    m = json.loads(line)
    method, rid = m.get("method"), m.get("id")
    if method is None:
        if rid == 1000 + turn["at"]:
            at = turn["at"]
            ended = {"sessionUpdate": "tool_call_update", "toolCallId": f"t{at}", "status": "failed" if at == FAILS else "completed"}
            if at in OUTPUT:
                ended["content"] = [{"type": "content", "content": {"type": "text", "text": OUTPUT[at]}}]
            update(ended)
            turn["at"] += 1
            ask()
    elif method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        turn.update(rid=rid, at=0)
        ask()
    elif method != "session/cancel" and rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
