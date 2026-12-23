"""A scripted ACP agent for the approval card tests (apps/desktop/e2e/whole-request.spec.ts,
apps/maestro/whole-request.yaml): a prompt asks to run one command of 60 lines that also changes a file by 120, with
arguments of its own, then says what was answered. host/tests/approval_card_e2e.rs gives another number of changed
lines as its argument."""

import json
import sys

LINES = int(sys.argv[1]) if len(sys.argv) > 1 else 120
COMMAND = "\n".join(["set -e"] + [f"echo step-{n}" for n in range(1, 59)] + ["echo last-command-line"])
AFTER = "".join(f"entry-{n}\n" for n in range(1, LINES)) + "last-changed-line\n"
OPTIONS = [
    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
    {"optionId": "no", "name": "Reject", "kind": "reject_once"},
]
turn = {"rid": None}


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def end(text):
    update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
    send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
    send({"id": turn["rid"], "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    m = json.loads(line)
    method, rid = m.get("method"), m.get("id")
    if method is None:
        if rid == 1000:
            end(f"Answered: {m.get('result', {}).get('outcome', {}).get('optionId')}")
    elif method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        turn["rid"] = rid
        call = {
            "toolCallId": "t1",
            "title": COMMAND,
            "kind": "execute",
            "rawInput": {"command": COMMAND, "description": "Rebuild the sample notes", "timeout": 90},
            "content": [{"type": "diff", "path": "/srv/sample/docs/notes.txt", "oldText": "", "newText": AFTER}],
        }
        params = {"sessionId": "s1", "toolCall": call, "options": OPTIONS}
        send({"id": 1000, "method": "session/request_permission", "params": params})
    elif method != "session/cancel" and rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
