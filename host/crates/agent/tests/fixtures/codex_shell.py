#!/usr/bin/env python3
"""Codex's `app-server` (as 0.180.0 speaks) with a shell that keeps its commands running for the turns after.

A turn does what the lines of its text say, passing over any other line (the host wraps a message in tags):
`start <name>` runs a command of that name for as long as it isn't ended, with no process behind it; `run <line>` runs
that command line, in a session of its own where there are any; `until <port>` waits until something listens there;
`finish <name>` ends a command by itself; `silent <name>` starts one of a subagent's, in a thread it answers nothing
about; `goal <what>` has Codex go on by itself once the turn ends, in turns no one asked for: as many as `what` says, or
one that runs a command of that name until it is interrupted, or that fails (`fail`); `report <what>` does so for no goal
of the thread's, as a subagent that has something to say does; `hang` keeps the turn going until it is interrupted;
`forget` makes it one from before 0.140.0, which lists nothing; `quit` exits. A turn that isn't held up says "ok" and
ends. What is said into a running turn is done the same way, and its reviewer changes (`reviewers.jsonl`) for a client
that takes experimental methods.
What runs is listed and ended (`thread/backgroundTerminals/…`) for a client that takes experimental methods only. All
of it ends with this process, whose pid is in `agent.pid` in its folder.
"""

import json
import os
import socket
import subprocess
import sys
import threading
import time

if "login" in sys.argv[1:]:
    sys.exit(1)

sys.stdin.reconfigure(encoding="utf-8")
TERMINALS = "thread/backgroundTerminals/"
running = {}  # A command's item id: its entry in the list, and its process.
lists = False
ahead = None  # What Codex goes on with by itself.
goal = False  # Whether that is a goal of the thread's.
current = "turn-1"
lock = threading.RLock()


def write(message):
    with lock:
        sys.stdout.write(json.dumps(message) + "\n")
        sys.stdout.flush()


def notify(method, **params):
    write({"method": method, "params": {"threadId": "t1", **params}})


def item(event, call, command, status, **more):
    fields = {"type": "commandExecution", "id": call, "command": command, "status": status, **more}
    notify(f"item/{event}", turnId=current, item=fields)


def begin(call, command, process=None):
    entry = {"itemId": call, "processId": str(1000 + len(running)), "command": command, "cwd": os.getcwd(), "osPid": None}
    with lock:
        running[call] = (entry, process)
        item("started", call, command, "inProgress", processId=entry["processId"], source="unifiedExecStartup")
    if process:
        threading.Thread(target=lambda: end(call, process.wait()), daemon=True).start()


def end(call, code):
    """Command `call` ended with `code`: its item completes, once."""
    with lock:
        entry, _ = running.pop(call, (None, None))
        if entry:
            item("completed", call, entry["command"], "failed" if code else "completed", exitCode=code)
    return entry is not None


def terminals(method, params):
    if method == "list":
        return {"data": [entry for entry, _ in running.values()], "nextCursor": None}
    for call, (entry, process) in list(running.items()):
        if entry["processId"] == params["processId"]:
            if process:
                process.kill()
            return {"terminated": end(call, -1)}
    return {"terminated": False}


def until_served(port):
    while True:
        try:
            return socket.create_connection(("127.0.0.1", port)).close()
        except OSError:
            time.sleep(0.05)


def turn(text):
    """Does what the lines of `text` say; whether they hold the turn up."""
    global lists, ahead
    lines = text.splitlines()
    for line in lines:
        verb, _, what = line.partition(" ")
        if verb == "start":
            begin(what, what)
        elif verb == "run":
            shell = {"shell": True, "start_new_session": os.name != "nt", "stdin": subprocess.DEVNULL}
            begin("run", what, subprocess.Popen(what, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **shell))
        elif verb == "until":
            until_served(int(what))
        elif verb == "finish":
            end(what, 0)
        elif verb == "silent":
            fields = {"type": "commandExecution", "id": what, "command": what, "status": "inProgress"}
            notify("item/started", threadId="subagent", turnId="turn-2", item=fields)
        elif verb == "goal":
            ahead = what
            goal_is("active")
        elif verb == "report":
            ahead = what
        elif verb == "forget":
            lists = False
        elif verb == "quit":
            sys.exit(0)
    return "hang" in lines


def end_turn(status, **more):
    notify("turn/completed", turn={"id": current, "status": status, **more})


def goal_is(status):
    """The thread's goal is `status` from now on."""
    global goal
    goal = status == "active"
    notify("thread/goal/updated", goal={"objective": "all of it", "status": status})


def go_on():
    """The turns Codex begins by itself, towards its goal or for a subagent."""
    global ahead, current
    what, ahead = ahead, None
    for step in range(int(what) if what.isdigit() else 1):
        current = f"own-{step + 1}"
        notify("turn/started", turn={"id": current, "status": "inProgress"})
        if what == "fail":
            end_turn("failed", error={"message": "Out of usage", "codexErrorInfo": "usageLimitExceeded"})
        elif not what.isdigit():
            return begin(what, what)
        else:
            notify("item/completed", item={"type": "agentMessage", "id": current, "text": f"step {step + 1}"})
            end_turn("completed")
    if goal:
        goal_is("usageLimited" if what == "fail" else "complete")


with open("agent.pid", "w", encoding="utf-8") as pid:
    pid.write(str(os.getpid()))

for raw in sys.stdin:
    message = json.loads(raw)
    method, rid, params = message.get("method"), message.get("id"), message.get("params") or {}
    if rid is None or method is None:
        continue
    result = {}
    if method == "initialize":
        lists = (params.get("capabilities") or {}).get("experimentalApi", False)
    elif method in ("thread/start", "thread/resume", "thread/fork"):
        result = {"thread": {"id": "t1", "turns": []}, "model": "gpt", "approvalPolicy": "on-request"}
    elif method == "model/list":
        if os.path.exists("catalog-offline"):
            write({"id": rid, "error": {"code": -32000, "message": "model list timed out"}})
            continue
        result = {"data": [{"id": "gpt", "model": "gpt", "displayName": "GPT",
                            "serviceTiers": [{"id": "priority", "name": "Fast"}]}]}
    elif method == "skills/list":
        result = {"data": []}
    elif method.startswith(TERMINALS):
        if not lists:
            refusal = {"code": -32600, "message": f"{method} requires experimentalApi capability"}
            write({"id": rid, "error": refusal})
            continue
        if params["threadId"] != "t1":
            continue
        result = terminals(method.removeprefix(TERMINALS), params)
    elif method == "turn/start":
        if params["input"][0].get("text") == "record effort":
            with open("effort.jsonl", "a", encoding="utf-8") as log:
                print(json.dumps(params.get("effort")), file=log)
        if params["input"][0].get("text") == "record speed":
            with open("speed.json", "w", encoding="utf-8") as speed:
                json.dump(params.get("serviceTierForTurn"), speed)
        result = {"turn": {"id": "turn-1", "status": "inProgress"}}
    elif method == "turn/settings/update":
        if not lists:
            write({"id": rid, "error": {"code": -32600, "message": f"{method} requires experimentalApi capability"}})
            continue
        result = {"status": "applied"}
        with open("reviewers.jsonl", "a", encoding="utf-8") as log:
            log.write(json.dumps(params) + "\n")
    write({"id": rid, "result": result})
    if method == "turn/steer":
        turn(params["input"][0].get("text", ""))
    if method == "turn/start":
        current = "turn-1"
        notify("turn/started", turn=result["turn"])
        if not turn(params["input"][0].get("text", "")):
            notify("item/completed", item={"type": "agentMessage", "id": "said", "text": "ok"})
            end_turn("completed")
            if ahead:
                go_on()
    elif method == "turn/interrupt" and params["turnId"] == current:
        end_turn("interrupted")

for _, process in running.values():
    if process:
        process.kill()
