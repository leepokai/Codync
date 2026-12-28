"""A stand-in `agy` (Antigravity's CLI) for the side question test: `acp` runs an ACP agent that wants to run one command
for every message, and asks first unless it was started with Turbo's `--dangerously-skip-permissions`, the way agy 1.5.25
does. Its answer says how it went: "turbo: True, asked: never", or "turbo: False, asked: " and what its request was
answered. It writes nothing: a side question's sandbox is read only."""

import json
import sys

ARGS = sys.argv[1:]
if ARGS == ["--version"]:
    print("1.5.25")
    sys.exit(0)
if ARGS[:1] != ["acp"]:
    sys.exit(f"unknown command: {ARGS}")
TURBO = "--dangerously-skip-permissions" in ARGS
MODES = {"currentModeId": "default", "availableModes": [{"id": "default", "name": "Default"}]}


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def ask(sid):
    """Asks to run the command, and returns the option picked."""
    options = [
        {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
        {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
    ]
    tool = {"toolCallId": "run", "title": "Run a command", "kind": "execute"}
    params = {"sessionId": sid, "toolCall": tool, "options": options}
    send({"id": "permission", "method": "session/request_permission", "params": params})
    for answer in map(json.loads, sys.stdin):
        if answer.get("id") == "permission":
            return answer.get("result", {}).get("outcome", {}).get("optionId", "cancelled")


for line in sys.stdin:
    m = json.loads(line)
    method, rid = m.get("method"), m.get("id")
    if method == "initialize":
        info = {"name": "Antigravity ACP Server", "version": "1.5.25"}
        capabilities = {"loadSession": True, "sessionCapabilities": {"resume": {}, "list": {}}}
        send({"id": rid, "result": {"protocolVersion": 1, "agentInfo": info, "agentCapabilities": capabilities}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1", "modes": MODES}})
    elif method in ("session/load", "session/resume"):
        send({"id": rid, "result": {"modes": MODES}})
    elif method == "session/prompt":
        sid = m["params"]["sessionId"]
        text = f"turbo: {TURBO}, asked: {'never' if TURBO else ask(sid)}"
        chunk = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
        send({"method": "session/update", "params": {"sessionId": sid, "update": chunk}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    elif method and rid is not None:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
