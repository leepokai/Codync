"""A scripted ACP agent for the approval cards of a script's calls (apps/desktop/e2e/script-approval.spec.ts,
apps/maestro/script-approval.yaml): a prompt runs a script as OpenCode's Code Mode does, whose calls each ask on the
script's own call. The first request says only the script, the second also which call it is (the format proposed in
anomalyco/opencode#67581). Then it says what was answered."""

import json
import sys

CODE = 'const notes = await tools.demo.list({ folder: "notes" });\nawait tools.shell({ command: "rm old-notes.txt" });\nreturn notes;'
OPTIONS = [
    {"optionId": "once", "name": "Allow once", "kind": "allow_once"},
    {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
    {"optionId": "reject", "name": "Reject", "kind": "reject_once"},
]
CALL = {"requestID": "per_2", "action": "shell", "input": {"command": "rm old-notes.txt"}}
turn = {"rid": None, "answers": []}


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def ask(rid, meta):
    call = {"toolCallId": "script", "name": "execute", "title": "execute", "kind": "other", "rawInput": {"code": CODE}, **meta}
    params = {"sessionId": "s1", "toolCall": call, "options": OPTIONS}
    send({"id": rid, "method": "session/request_permission", "params": params})


for line in sys.stdin:
    m = json.loads(line)
    method, rid = m.get("method"), m.get("id")
    if method is None:
        turn["answers"].append(m.get("result", {}).get("outcome", {}).get("optionId") or "none")
        if rid == 1000:
            ask(1001, {"_meta": {"opencode/codemode-permission": CALL}})
        else:
            text = "Answered: " + ", ".join(turn["answers"])
            update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
            send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
            send({"id": turn["rid"], "result": {"stopReason": "end_turn"}})
    elif method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        turn.update(rid=rid, answers=[])
        ask(1000, {})
    elif method != "session/cancel" and rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
