"""ACP agent that goes on for a while once it is told to stop, as one that finishes a step first (#1792). A prompt with
HOLD says "Working on it" and works until it is cancelled. Then it thinks, writes, plans, runs a command and asks to run
another, and ends its turn only once the file `end-now` is in its folder. Any other prompt answers "Got it". It logs each
answer the host gives to `responses.jsonl` in its folder."""

import json
import os
import sys
import threading
import time

lock = threading.Lock()


def send(value):
    with lock:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(value):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": value}})


def text(kind, words):
    update({"sessionUpdate": kind, "content": {"type": "text", "text": words}})


def wind_down(prompt):
    text("agent_thought_chunk", "One more thing to check")
    text("agent_message_chunk", ", and here is more of it")
    update({"sessionUpdate": "plan", "entries": [{"content": "Go on", "priority": "high", "status": "pending"}]})
    step = {"toolCallId": "late", "title": "Clean up", "kind": "execute"}
    update({"sessionUpdate": "tool_call", **step, "status": "completed"})
    options = [{"optionId": "yes", "name": "Allow", "kind": "allow_once"},
               {"optionId": "no", "name": "Reject", "kind": "reject_once"}]
    asked = {"toolCallId": "asked", "title": "Write notes.md", "kind": "edit"}
    send({"id": 900, "method": "session/request_permission",
          "params": {"sessionId": "s1", "toolCall": asked, "options": options}})
    while not os.path.exists("end-now"):
        time.sleep(0.02)
    os.remove("end-now")
    send({"id": prompt, "result": {"stopReason": "cancelled"}})


working = None  # the prompt that waits for session/cancel

for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None:
        with open("responses.jsonl", "a", encoding="utf-8") as responses:
            responses.write(json.dumps(message) + "\n")
    elif method == "session/cancel" and working is not None:
        threading.Thread(target=wind_down, args=(working,), daemon=True).start()
        working = None
    elif rid is None:
        continue
    elif method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method == "session/prompt":
        if "HOLD" in json.dumps(message["params"]["prompt"]):
            working = rid
            text("agent_message_chunk", "Working on it")
        else:
            text("agent_message_chunk", "Got it")
            send({"id": rid, "result": {"stopReason": "end_turn"}})
    else:
        send({"id": rid, "result": {"sessionId": "s1"}})
