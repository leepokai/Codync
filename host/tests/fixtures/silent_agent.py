"""ACP agent that can go silent in a turn, as one whose provider is down does (#1793): run as `silent_agent.py <name>`, it
answers "<name> answered" at once, unless `<name>.silent` was made in its folder since it started. Then it holds the prompt
until that file is gone, and other files say what it does meanwhile:

- `<name>.meter`: it goes on reporting what it uses (`usage_update`), which says nothing of its work.
- `<name>.began`: it says "Looking into it" first.
- `<name>.calls`: it opens a call of a tool first, which stays open.
- `<name>.asks`: it asks for a permission first.
- `<name>.deaf`: it ignores the Stop.

A message steered into its turn joins it without a word. Its sessions load again, unless there is `<name>.refuses` (it
refuses to) or `<name>.forgets` (one started since doesn't offer to). Every request goes to `<name>.jsonl`."""

import json
import os
import queue
import sys
import threading
import time

STARTED = time.time()
NAME = sys.argv[1]
lines = queue.Queue()
sessions = 0
# The id and session of the prompt it holds.
held = None


def does(how):
    return os.path.exists(f"{NAME}.{how}")


def silent():
    return does("silent") and os.path.getmtime(f"{NAME}.silent") > STARTED


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(sid, update):
    send({"method": "session/update", "params": {"sessionId": sid, "update": update}})


def say(sid, text):
    update(sid, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})


def answer(rid, sid):
    say(sid, f"{NAME} answered")
    send({"id": rid, "result": {"stopReason": "end_turn"}})


def go_silent(rid, sid):
    if does("began"):
        say(sid, "Looking into it")
    tool = {"toolCallId": f"call-{rid}", "title": "npm run build", "kind": "execute", "status": "pending"}
    if does("calls"):
        update(sid, {"sessionUpdate": "tool_call", **tool})
    if does("asks"):
        choices = [{"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                   {"optionId": "no", "name": "Reject", "kind": "reject_once"}]
        send({"id": f"may-{rid}", "method": "session/request_permission",
              "params": {"sessionId": sid, "toolCall": tool, "options": choices}})


def read():
    for line in sys.stdin:
        lines.put(line)
    lines.put(None)


threading.Thread(target=read, daemon=True).start()
while True:
    try:
        line = lines.get(timeout=0.1)
    except queue.Empty:
        if held and not silent():
            answer(*held)
            held = None
        elif held and does("meter"):
            update(held[1], {"sessionUpdate": "usage_update", "used": 1000, "size": 100000})
        continue
    if line is None:
        break
    message = json.loads(line)
    method, rid, params = message.get("method"), message.get("id"), message.get("params") or {}
    if method == "session/cancel" and held and not does("deaf"):
        send({"id": held[0], "result": {"stopReason": "cancelled"}})
        held = None
    if method is None or rid is None:
        continue
    with open(f"{NAME}.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": not does("forgets")},
                                    "_meta": {"steering": {"supported": True}}}})
    elif method == "session/new":
        sessions += 1
        send({"id": rid, "result": {"sessionId": f"{NAME}-{os.getpid()}-{sessions}"}})
    elif method == "session/load" and does("refuses"):
        send({"id": rid, "error": {"code": -32002, "message": "no such session"}})
    elif method == "session/load":
        send({"id": rid, "result": {}})
    elif method == "_session/steering":
        send({"id": rid, "result": {"outcome": "injected"}})
    elif method == "session/prompt" and silent():
        held = (rid, params["sessionId"])
        go_silent(*held)
    elif method == "session/prompt":
        answer(rid, params["sessionId"])
    else:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
