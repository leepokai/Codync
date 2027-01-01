"""ACP agent whose state breaks while it sits idle, like one whose files vanished under it: its first session opens
and answers, and every later session/new in the same process fails with an uncategorized internal error, in the words
of `broken` in its folder when that is there. A new process works again. Each start appends a line to `starts` in its
folder. A prompt with `DETACH` leaves a process running in a session of its own, like a dev server, which ends with the
agent."""

import json
import os
import subprocess
import sys

opened = 0
detached = []

with open("starts", "a", encoding="utf-8") as starts:
    starts.write("started\n")


def send(value):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
    sys.stdout.flush()


def broken():
    words = "ENOENT: no such file or directory"
    if os.path.exists("broken"):
        with open("broken", encoding="utf-8") as f:
            words = f.read()
    return {"code": -32603, "message": f"Internal error: {words}"}


def say(sid, text):
    update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
    send({"method": "session/update", "params": {"sessionId": sid, "update": update}})


for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params") or {}
    if "id" not in message or method is None:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        opened += 1
        if opened > 1:
            send({"id": message["id"], "error": broken()})
        else:
            send({"id": message["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        if "DETACH" in params["prompt"][0]["text"]:
            # It waits on a pipe the agent holds open.
            waiting = [sys.executable, "-c", "import sys; sys.stdin.read()"]
            detached.append(subprocess.Popen(waiting, stdin=subprocess.PIPE, start_new_session=True))
        say(params["sessionId"], "pong")
        send({"id": message["id"], "result": {"stopReason": "end_turn"}})
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
