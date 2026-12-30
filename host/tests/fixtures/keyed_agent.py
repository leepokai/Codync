"""ACP agent that says which key it runs on, for keys the user changes while it runs. `keyed_agent.py <VARIABLE>` reads its
key from that variable as it starts, and its sign-in asks for it (`authMethods`), so its sheet has a key form while it needs
one: it opens no new session without a key. It answers each message with the key, how many it answered since it started and
whether it reopened its session: "old answered, 1 since it started, new session". On the key `old`, a message with
`[old expired]` is refused for auth. One with `[ask]` first asks to edit a file and waits for the answer."""

import json
import os
import sys

VARIABLE = sys.argv[1]
KEY = os.environ.get(VARIABLE) or "no key"
METHOD = {"id": "key", "name": "Stand-in key", "type": "env_var", "vars": [{"name": VARIABLE, "label": "Stand-in key"}]}
answered = 0
session = "new session"
asking = None  # the message that waits for the user's answer


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def refuse(rid):
    send({"id": rid, "error": {"code": -32000, "message": "Authentication required"}})


def answer(rid):
    global answered
    answered += 1
    text = f"{KEY} answered, {answered} since it started, {session}"
    update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
    send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
    send({"id": rid, "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if rid == "ask":
        answer(asking)
    if method is None or rid is None:
        continue
    prompt = json.dumps(message["params"]["prompt"]) if method == "session/prompt" else ""
    if method == "initialize":
        capabilities = {"loadSession": True, "sessionCapabilities": {"resume": {}}}
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": capabilities, "authMethods": [METHOD]}})
    elif f"[{KEY} expired]" in prompt or (method == "session/new" and not os.environ.get(VARIABLE)):
        refuse(rid)
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/resume":
        session = "same session"
        send({"id": rid, "result": {}})
    elif "[ask]" in prompt:
        asking = rid
        call = {"toolCallId": "edit", "title": "Edit notes.md", "kind": "edit", "status": "pending"}
        options = [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                   {"optionId": "reject", "name": "Reject", "kind": "reject_once"}]
        send({"id": "ask", "method": "session/request_permission",
              "params": {"sessionId": "s1", "toolCall": call, "options": options}})
    elif method == "session/prompt":
        answer(rid)
    else:
        send({"id": rid, "result": {}})
