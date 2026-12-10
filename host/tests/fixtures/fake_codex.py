#!/usr/bin/env python3
"""Codex's `app-server` as far as one turn that asks to approve an MCP tool call goes, as Codex 0.172 asks it: an
`mcpServer/elicitation/request` with no fields, marked `codex_approval_kind: mcp_tool_call`.

Codex starts three calls to the same tool first, the last two with the same arguments, and asks to approve both of
those at once. The turn ends once the client answered both; the answers, in the order asked, are written to
`FAKE_CODEX_ANSWER`.
"""

import json
import os
import sys

if sys.argv[1:] != ["app-server"]:
    sys.exit(1)  # `login status` and the like: not signed in


def send(body):
    print(json.dumps(body), flush=True)


APPROVAL = {
    "threadId": "t1",
    "turnId": "u1",
    "serverName": "demo",
    "environmentId": None,
    "mode": "form",
    "message": 'Allow the demo MCP server to run tool "echo"?',
    "requestedSchema": {"type": "object", "properties": {}},
    "_meta": {
        "codex_approval_kind": "mcp_tool_call",
        "persist": ["session", "always"],
        "tool_name": "echo",
        "tool_params": {"text": "hi"},
    },
}

APPROVALS = (900, 901)
answers = {}

for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if method == "initialize":
        send({"id": message["id"], "result": {}})
    elif method in ("thread/start", "thread/resume"):
        send({"id": message["id"], "result": {"thread": {"id": "t1", "turns": []}, "model": "gpt-test"}})
    elif method == "model/list":
        send({"id": message["id"], "result": {"data": []}})
    elif method == "turn/start":
        send({"id": message["id"], "result": {"turn": {"id": "u1"}}})
        send({"method": "turn/started", "params": {"threadId": "t1", "turn": {"id": "u1"}}})
        for call, text in (("call_0", "other"), ("call_1", "hi"), ("call_2", "hi")):
            item = {"type": "mcpToolCall", "id": call, "server": "demo", "tool": "echo", "status": "inProgress",
                    "arguments": {"text": text}}
            send({"method": "item/started", "params": {"threadId": "t1", "turnId": "u1", "item": item}})
        for request in APPROVALS:
            send({"id": request, "method": "mcpServer/elicitation/request", "params": APPROVAL})
    elif message.get("id") in APPROVALS and not method:
        answers[message["id"]] = message.get("result")
        if len(answers) < len(APPROVALS):
            continue
        with open(os.environ["FAKE_CODEX_ANSWER"], "w") as out:
            json.dump([answers[request] for request in APPROVALS], out)
        send({"method": "turn/completed", "params": {"threadId": "t1", "turn": {"id": "u1", "status": "completed"}}})
    elif "id" in message and method:
        send({"id": message["id"], "result": {}})
