#!/usr/bin/env python3
"""A scripted Codex that cites web pages the way its models do (#782), behind Codync's own Codex adapter.

Started as a custom bot's command it becomes the adapter (`codync-host agent-native codex <this file>`, on the host that
started it), which starts it again as `<this file> app-server`. Each turn searches the web (a `webSearch` item whose
`results` name the pages), sends a message with a citation through `send_message` when asked to `send`, and else
streams a reply with one in small pieces. Both cite a page the search found and one it didn't. macOS and Linux.
"""

import json
import os
import subprocess
import sys

PAGE = "https://example.com/report"
CITED = "Fact one.\ue200cite\ue202turn0search0\ue202turn9view9\ue201 Fact two.\ue200cite\ue202turn9view9\ue201"
THREAD = "citing"


def host():
    """The codync-host that started this process: the first one among its ancestors."""
    pid = os.getppid()
    while pid > 1:
        if sys.platform == "linux":
            path = os.readlink(f"/proc/{pid}/exe")
        else:
            path = subprocess.check_output(["ps", "-o", "comm=", "-p", str(pid)], text=True).strip()
        if os.path.basename(path).startswith("codync-host"):
            return path
        pid = int(subprocess.check_output(["ps", "-o", "ppid=", "-p", str(pid)], text=True))
    raise SystemExit("no codync-host started this")


def send(value):
    print(json.dumps(value), flush=True)


def notify(method, **params):
    send({"method": method, "params": {"threadId": THREAD, **params}})


def send_message(server, text):
    calls = [
        ("initialize", {"protocolVersion": "2025-06-18"}),
        ("tools/call", {"name": "send_message", "arguments": {"to": "user", "text": text}}),
    ]
    command = [server["command"], *server["args"]]
    env = {**os.environ, **server["env"]}
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env) as mcp:
        for number, (method, params) in enumerate(calls):
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params}) + "\n")
            mcp.stdin.flush()
            mcp.stdout.readline()


def turn(number, prompt, chat):
    ids = {"id": f"turn{number}", "items": []}
    notify("turn/started", turn={**ids, "status": "inProgress"})
    search = {"id": f"search{number}", "type": "webSearch", "query": "the report", "action": None}
    notify("item/started", item=search)
    results = [{"type": "text_result", "ref_id": "turn0search0", "url": PAGE, "title": "Report"}]
    notify("item/completed", item={**search, "results": results})
    if "send" in prompt:
        send_message(chat, CITED)
    else:
        message = f"message{number}"
        for at in range(0, len(CITED), 5):
            notify("item/agentMessage/delta", itemId=message, delta=CITED[at : at + 5])
        notify("item/completed", item={"id": message, "type": "agentMessage", "text": CITED})
    notify("turn/completed", turn={**ids, "status": "completed"})


def app_server():
    chat = None
    turns = 0
    for line in sys.stdin:
        request = json.loads(line)
        if "id" not in request or "method" not in request:
            continue
        method, params = request["method"], request.get("params") or {}
        result = {}
        if method == "thread/start":
            chat = params["config"].get("mcp_servers.chat")
            result = {"thread": {"id": THREAD}, "model": "scripted", "approvalPolicy": "on-request",
                      "approvalsReviewer": "user", "sandbox": {"type": "workspaceWrite"}}
        elif method == "model/list":
            result = {"data": []}
        send({"id": request["id"], "result": result})
        if method == "turn/start":
            turns += 1
            turn(turns, " ".join(part.get("text", "") for part in params["input"]), chat)


if sys.argv[1:2] == ["app-server"]:
    app_server()
elif len(sys.argv) == 1:
    binary = host()
    os.execv(binary, [binary, "agent-native", "codex", os.path.abspath(__file__)])
