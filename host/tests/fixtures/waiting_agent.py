"""ACP agent that waits for work of its own and is compacted beside it, as Codync's adapter shows Claude Code. A message
with WAIT starts a workflow (`review`), a command (`tests`) and a subagent (`search`), reports 150k tokens in use and
ends its turn; any other is answered at once.

A file in its folder, which it takes, says what comes next: `end-<work>` ends that work, and `compacted` the compaction a
`/compact` began. It begins a turn by itself about work that ended, after the compaction about work that ended during
it, which says how many compactions its session has been through. Each request is appended to `requests.jsonl`.
"""
import json
import os
import sys
import threading
import time

WORK = {"review": "workflow", "tests": "shell", "search": "other"}
SESSION = "s1"

writing = threading.Lock()
# The id of the `/compact` it runs.
compacting = None
compactions = 0
# Work that ended with no turn about it yet.
ended = []
own_turns = 0


def send(value):
    with writing:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(kind, **fields):
    send({"method": "session/update", "params": {"sessionId": SESSION, "update": {"sessionUpdate": kind, **fields}}})


def say(text):
    update("agent_message_chunk", content={"type": "text", "text": text})


def told(name):
    """Whether the file `name` is in its folder, which it takes."""
    try:
        os.remove(name)
    except FileNotFoundError:
        return False
    return True


def begin_own_turn():
    global own_turns
    own_turns += 1
    turn = f"turn-{own_turns}"
    update("async_task_spawned", asyncTaskId=turn, taskType="turn", name="Claude is working")
    say(f"Ended after {compactions} compactions: {', '.join(ended)}.")
    ended.clear()
    update("async_task_state_update", asyncTaskId=turn, state="completed")


def watch():
    global compacting, compactions
    while True:
        for work in WORK:
            if told(f"end-{work}"):
                update("async_task_state_update", asyncTaskId=work, state="completed")
                ended.append(work)
        if compacting is not None and told("compacted"):
            compactions += 1
            update("compaction_update", compactionId="c1", status="completed",
                   summary=[{"type": "text", "text": "It waits for its work."}])
            answered, compacting = compacting, None
            send({"id": answered, "result": {"stopReason": "end_turn"}})
        if ended and compacting is None:
            begin_own_turn()
        time.sleep(0.02)


threading.Thread(target=watch, daemon=True).start()

for line in sys.stdin:
    request = json.loads(line)
    method, params = request.get("method"), request.get("params", {})
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    result = {}
    if method == "initialize":
        result = {"protocolVersion": 1,
                  "agentCapabilities": {"loadSession": True, "_meta": {"claudeCode": {}}},
                  "_meta": {"jetbrains": {"air": {"version": 1, "capabilities": ["asyncTasks"]}}}}
    elif method == "session/new":
        result = {"sessionId": SESSION}
    elif method == "session/prompt":
        text = params["prompt"][0]["text"]
        result = {"stopReason": "end_turn"}
        if text.startswith("/compact"):
            update("compaction_update", compactionId="c1", status="in_progress")
            compacting = request["id"]
            continue
        if "WAIT" in text:
            for work, kind in WORK.items():
                update("async_task_spawned", asyncTaskId=work, taskType=kind, name=work)
            update("usage_update", used=150000, size=1000000)
        say("Waiting." if "WAIT" in text else "Heard.")
    if "id" in request:
        send({"id": request["id"], "result": result})
