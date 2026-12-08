#!/usr/bin/env python3
"""Codex's `app-server` as far as one turn that asks to approve an MCP tool call goes, as Codex 0.172 asks it: an
`mcpServer/elicitation/request` with no fields, marked `codex_approval_kind: mcp_tool_call`.

Codex starts two calls to the same tool first; the approval is for the second. The turn ends once the client
answers; the answer is written to `FAKE_CODEX_ANSWER`.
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
        for call, text in (("call_0", "other"), ("call_1", "hi")):
            item = {"type": "mcpToolCall", "id": call, "server": "demo", "tool": "echo", "status": "inProgress",
                    "arguments": {"text": text}}
            send({"method": "item/started", "params": {"threadId": "t1", "turnId": "u1", "item": item}})
        send({"id": 900, "method": "mcpServer/elicitation/request", "params": APPROVAL})
    elif message.get("id") == 900:
        with open(os.environ["FAKE_CODEX_ANSWER"], "w") as out:
            json.dump(message.get("result"), out)
        send({"method": "turn/completed", "params": {"threadId": "t1", "turn": {"id": "u1", "status": "completed"}}})
    elif "id" in message and method:
        send({"id": message["id"], "result": {}})
