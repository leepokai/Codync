#!/usr/bin/env python3
"""Codex's `app-server` (protocol v2), as far as Codync's adapter needs it to ask about MCP tool calls.

One turn starts three calls to `demo.echo` (the second and third with the same arguments), then asks to approve them
as Codex 0.172.0 does (#822): `mcpServer/elicitation/request` with an empty form marked
`codex_approval_kind: mcp_tool_call`, which names the server, tool and arguments but not the call. It asks one at a
time, for the identical calls and then for `demo.ping`, which never started. Each answer is written as a JSON line to
`FAKE_CODEX_ANSWERS`, and the turn completes once all are in.
"""

import json
import os
import sys

THREAD = "thread-1"
TURN = "turn-1"
CALLS = [("call_0", {"text": "one"}), ("call_1", {"text": "two"}), ("call_2", {"text": "two"})]
ASKS = [(900, "echo", {"text": "two"}), (901, "echo", {"text": "two"}), (902, "ping", {})]


def send(body):
    print(json.dumps(body), flush=True)


def notify(method, params):
    send({"method": method, "params": params})


def item(call_id, arguments, status, result=None):
    return {"type": "mcpToolCall", "id": call_id, "server": "demo", "tool": "echo", "status": status,
            "arguments": arguments, "result": result, "error": None}


def approval(request_id, tool, arguments):
    meta = {"codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"], "tool_name": tool,
            "tool_params": arguments}
    send({"id": request_id, "method": "mcpServer/elicitation/request", "params": {
        "threadId": THREAD, "turnId": TURN, "serverName": "demo", "environmentId": None, "mode": "form",
        "message": f'Allow the demo MCP server to run tool "{tool}"?',
        "requestedSchema": {"type": "object", "properties": {}}, "_meta": meta}})


def answer_to(request_id):
    while True:
        message = json.loads(sys.stdin.readline())
        if message.get("id") == request_id and "method" not in message:
            return message


def run_turn():
    notify("turn/started", {"threadId": THREAD, "turn": {"id": TURN, "status": "inProgress"}})
    for call_id, arguments in CALLS:
        notify("item/started", {"threadId": THREAD, "turnId": TURN, "item": item(call_id, arguments, "inProgress")})
    # Codex asks again only once the card before is answered, so which call each ask gets is certain.
    for request_id, tool, arguments in ASKS:
        approval(request_id, tool, arguments)
        answer = answer_to(request_id)
        with open(os.environ["FAKE_CODEX_ANSWERS"], "a") as out:
            out.write(json.dumps(answer) + "\n")
    for call_id, arguments in CALLS:
        result = {"content": [{"type": "text", "text": arguments["text"]}]}
        notify("item/completed", {"threadId": THREAD, "turnId": TURN,
                                  "item": item(call_id, arguments, "completed", result)})
    notify("turn/completed", {"threadId": THREAD, "turn": {"id": TURN, "status": "completed", "items": []}})


def main():
    if sys.argv[1:] != ["app-server"]:
        print("Logged in using an API key")
        return
    for line in iter(sys.stdin.readline, ""):
        message = json.loads(line)
        method, request_id = message.get("method"), message.get("id")
        if request_id is None:
            continue
        if method == "account/read":
            send({"id": request_id, "result": {"account": None, "requiresOpenaiAuth": False}})
        elif method == "thread/start":
            send({"id": request_id, "result": {"thread": {"id": THREAD, "turns": []}, "model": "gpt-test",
                                               "approvalPolicy": "on-request", "approvalsReviewer": "user",
                                               "sandbox": {"type": "readOnly"}}})
        elif method == "model/list":
            send({"id": request_id, "result": {"data": []}})
        elif method == "turn/start":
            send({"id": request_id, "result": {"turn": {"id": TURN, "status": "inProgress", "items": []}}})
            run_turn()
        else:
            send({"id": request_id, "result": {}})


main()
