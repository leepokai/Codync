"""A scripted ACP agent for the settled approval row test (apps/desktop/e2e/request-line-overflow.spec.ts): a prompt
with `ASK:N` in it asks N folder trust requests one after another, each answer named with a long unbroken path, the way
agents name a folder trust answer; then it says "done"."""

import json
import re
import sys
import threading

PATH = "~/.codync/worktrees/57af40ee-7585-4ab5-89c1-a85f9684ca46/35a3bece-8238-4de8-8f4e-99b06c507dd9/packages/app"
pending = {}
next_id = [100]


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def update(sid, value):
    send({"method": "session/update", "params": {"sessionId": sid, "update": value}})


def ask(sid, call):
    """Asks for one folder trust and waits for the answer."""
    title = f"Trust {PATH}"
    update(sid, {"sessionUpdate": "tool_call", "toolCallId": call, "title": title, "kind": "other", "status": "pending"})
    next_id[0] += 1
    rid = next_id[0]
    answered = threading.Event()
    pending[rid] = answered
    options = [
        {"optionId": "allow", "name": f"Yes, trust {PATH}", "kind": "allow_once"},
        {"optionId": "no", "name": "No", "kind": "reject_once"},
    ]
    tool = {"toolCallId": call, "title": title, "kind": "other"}
    send({"id": rid, "method": "session/request_permission", "params": {"sessionId": sid, "toolCall": tool, "options": options}})
    answered.wait()
    update(sid, {"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "completed"})


def turn(sid, rid, text):
    count = re.search(r"ASK:(\d+)", text)
    for n in range(int(count.group(1)) if count else 1):
        ask(sid, f"t{n}")
    update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "done"}})
    send({"id": rid, "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m:
        event = pending.pop(m.get("id"), None)
        if event:
            event.set()
        continue
    method, rid = m["method"], m.get("id")
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        prompt = "".join(part.get("text", "") for part in m["params"]["prompt"])
        threading.Thread(target=turn, args=(m["params"]["sessionId"], rid, prompt)).start()
    elif method == "session/cancel":
        for event in list(pending.values()):
            event.set()
    elif rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
