"""ACP agent for a background job whose `session/delete` is held until the test lets it go.

It writes `delete.entered` in the folder given as its first argument, then answers `session/delete` only once
`delete.release` exists there. That puts a real pause + resume inside the job's asynchronous cleanup, after the
answer is in. Its prompt answer is a line the namer parses."""

import json
import os
import sys
import time

barrier = sys.argv[1]


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def wait_for(name):
    path = os.path.join(barrier, name)
    while not os.path.exists(path):
        time.sleep(0.01)


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None or rid is None:
        continue
    if method == "initialize":
        send(
            {
                "id": rid,
                "result": {
                    "protocolVersion": 1,
                    "agentCapabilities": {
                        "loadSession": False,
                        "sessionCapabilities": {"delete": {}, "close": {}},
                    },
                },
            }
        )
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "cleanup"}})
    elif method == "session/prompt":
        text = {"type": "text", "text": "name: Cleanup Test"}
        update = {"sessionUpdate": "agent_message_chunk", "content": text}
        send({"method": "session/update", "params": {"sessionId": "cleanup", "update": update}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    elif method == "session/delete":
        open(os.path.join(barrier, "delete.entered"), "w", encoding="utf-8").close()
        wait_for("delete.release")
        send({"id": rid, "result": {}})
    else:
        send({"id": rid, "result": {}})
