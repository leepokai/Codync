"""ACP agent that, like Kimi Code 2.11.0, may count a stopped turn as still running: after a cancelled prompt with
`LOSE`, every later prompt in the same process is refused as busy. A new process works again and reopens the session.
Each start appends a line to `starts` in its folder. A prompt with `DETACH` leaves a process running in a session of its
own, like a dev server, which ends with the agent."""

import json
import subprocess
import sys

BUSY = {
    "code": -32600,
    "message": "Invalid request: another turn is already in progress",
    "data": {"code": "turn.agent_busy"},
}
waiting = None
busy = False
detached = []

with open("starts", "a", encoding="utf-8") as starts:
    starts.write("started\n")


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params") or {}
    if method == "session/cancel" and waiting is not None:
        send({"id": waiting, "result": {"stopReason": "cancelled"}})
        waiting, busy = None, True
    if "id" not in message or method is None:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method == "session/new":
        send({"id": message["id"], "result": {"sessionId": "s1"}})
    elif method == "session/load":
        send({"id": message["id"], "result": {}})
    elif method == "session/prompt":
        text = params["prompt"][-1]["text"]
        if busy:
            send({"id": message["id"], "error": BUSY})
        elif "LOSE" in text:
            waiting = message["id"]
        else:
            if "DETACH" in text:
                # It waits on a pipe the agent holds open.
                command = [sys.executable, "-c", "import sys; sys.stdin.read()"]
                detached.append(subprocess.Popen(command, stdin=subprocess.PIPE, start_new_session=True))
            update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "pong"}}
            send({"method": "session/update", "params": {"sessionId": params["sessionId"], "update": update}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
