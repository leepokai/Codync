"""A scripted ACP agent for the settled approval line test (apps/desktop/e2e/request-line-overflow.spec.ts): a prompt
with `ASK:N` in it asks N folder trusts one after another, each answer named with a long unbroken path, the way agents
name a folder trust answer; then it says "done"."""

import json
import re
import sys

PATH = "~/.codync/worktrees/57af40ee-7585-4ab5-89c1-a85f9684ca46/35a3bece-8238-4de8-8f4e-99b06c507dd9/packages/app"
TITLE = f"Trust {PATH}"
OPTIONS = [
    {"optionId": "allow", "name": f"Yes, trust {PATH}", "kind": "allow_always"},
    {"optionId": "no", "name": "No", "kind": "reject_once"},
]
# The prompt being answered: its request id and how many trusts it still asks.
turn = {"rid": None, "left": 0, "asked": 0}


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def update(value):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": value}})


def next_step():
    """Asks the next trust (its request id is 1000 + its number), or ends the turn once none is left."""
    if turn["left"] == 0:
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "done"}})
        send({"id": turn["rid"], "result": {"stopReason": "end_turn"}})
        return
    turn["left"] -= 1
    turn["asked"] += 1
    call = f"t{turn['asked']}"
    update({"sessionUpdate": "tool_call", "toolCallId": call, "title": TITLE, "kind": "other", "status": "pending"})
    tool = {"toolCallId": call, "title": TITLE, "kind": "other"}
    params = {"sessionId": "s1", "toolCall": tool, "options": OPTIONS}
    send({"id": 1000 + turn["asked"], "method": "session/request_permission", "params": params})


for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m:
        if turn["rid"] is not None and isinstance(m.get("id"), int) and m["id"] > 1000:
            update({"sessionUpdate": "tool_call_update", "toolCallId": f"t{m['id'] - 1000}", "status": "completed"})
            next_step()
        continue
    method, rid = m["method"], m.get("id")
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        count = re.search(r"ASK:(\d+)", "".join(part.get("text", "") for part in m["params"]["prompt"]))
        turn.update(rid=rid, left=int(count.group(1)) if count else 1)
        next_step()
    elif method == "session/cancel":
        if turn["rid"] is not None:
            send({"id": turn["rid"], "result": {"stopReason": "cancelled"}})
            turn.update(rid=None, left=0)
    elif rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
