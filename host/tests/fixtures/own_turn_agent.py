"""ACP agent that begins turns by itself in a bot's chat, as Codync's Claude Code adapter reports them to a client that
asks (`_meta.codync.ownTurns`): after each prompt it answers, it waits for the file `wake` in its folder, which holds what
the turn says (`pass` ends a `(pass)`; `slow` says nothing until the host cancels it; `limit` edits a file and fails
out of usage), and begins one. It logs each
`initialize` and cancel to calls.jsonl."""

import json
import os
import sys
import threading
import time

write_lock = threading.Lock()
cancelled = threading.Event()
LIMIT = {"code": -32603, "message": "You've hit your weekly limit", "data": {"errorKind": "rate_limit"}}


def send(value):
    with write_lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(session, value):
    send({"method": "session/update", "params": {"sessionId": session, "update": value}})


def log(value):
    with open("calls.jsonl", "a", encoding="utf-8") as f:
        f.write(json.dumps(value) + "\n")


def wake(session):
    while not os.path.exists("wake"):
        time.sleep(0.02)
    with open("wake", encoding="utf-8") as f:
        said = f.read()
    os.remove("wake")
    cancelled.clear()
    update(session, {"sessionUpdate": "async_task_spawned", "asyncTaskId": "turn-1", "name": "Claude is working",
                     "taskType": "turn"})
    ended = {"state": "completed"}
    if said == "slow":
        cancelled.wait(20)
    elif said == "limit":
        diff = {"type": "diff", "path": "report.txt", "oldText": "", "newText": "half\n"}
        update(session, {"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Edit report.txt", "kind": "edit",
                         "status": "completed", "content": [diff]})
        ended = {"state": "failed", "error": LIMIT}
    else:
        text = "(pass)" if said == "pass" else said
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})
    update(session, {"sessionUpdate": "async_task_state_update", "asyncTaskId": "turn-1", **ended})


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    params = message.get("params", {})
    if method == "session/cancel":
        log({"cancel": params.get("sessionId")})
        cancelled.set()
    if method is None or rid is None:
        continue
    if method == "initialize":
        log({"asks": params["clientCapabilities"].get("_meta")})
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method in ("session/new", "session/load"):
        send({"id": rid, "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        update("s1", {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Started."}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
        threading.Thread(target=wake, args=("s1",), daemon=True).start()
    else:
        send({"id": rid, "result": {}})
