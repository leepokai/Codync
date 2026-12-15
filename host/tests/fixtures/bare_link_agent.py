"""ACP fixture for a dev server's address returned as plain text (#1012): answers with the address the user then opens,
the way an agent reports a preview server it started."""
import json
import sys


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(value):
    send({"method": "session/update", "params": {"sessionId": "bare-link", "update": value}})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}
    elif method == "session/new":
        result = {"sessionId": "bare-link"}
    elif method == "session/prompt":
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Preview running at http://localhost:18186."}})
        result = {"stopReason": "end_turn"}
    else:
        continue
    send({"id": request["id"], "result": result})
