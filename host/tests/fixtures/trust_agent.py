"""A stand-in `cursor-agent` for the folder trust test: `status` says it's logged in; `acp` runs an ACP agent that, the
way cursor-agent 2026.12.15 does, answers `session/new` with "Workspace Trust Required" unless it was started with
`--trust`. Each start appends `trust` or `plain` to `trust.launches` in its folder; a prompt answers "cursor answered"."""

import json
import os
import sys

ARGS = sys.argv[1:]
if ARGS[:1] == ["status"]:
    print("Logged in as tester@example.com")
    sys.exit(0)
if ARGS[:1] != ["acp"]:
    sys.exit(f"unknown command: {ARGS}")
TRUSTED = "--trust" in ARGS
with open("trust.launches", "a") as launches:
    launches.write("trust\n" if TRUSTED else "plain\n")


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    m = json.loads(line)
    if "method" not in m:
        continue
    method, rid = m["method"], m.get("id")
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        if TRUSTED:
            send({"id": rid, "result": {"sessionId": "s1"}})
        else:
            message = (
                f"Invalid request: Workspace Trust Required: {os.getcwd()} is not trusted. Run 'agent' in this folder "
                "interactively to decide, or start the ACP server with --trust, --yolo, or -f if you trust it."
            )
            send({"id": rid, "error": {"code": -32600, "message": message}})
    elif method == "session/prompt":
        sid = m["params"]["sessionId"]
        chunk = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "cursor answered"}}
        send({"method": "session/update", "params": {"sessionId": sid, "update": chunk}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    elif rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
