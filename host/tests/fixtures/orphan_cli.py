#!/usr/bin/env python3
"""Claude Code (`-p`) or Codex (`app-server`) as Codync's adapters drive them, in the middle of a turn that never ends:
it works on after its input closes, as the real ones do. In its folder it notes each start in `cli.pid` (its pid and
the adapter's), the pid of a command it runs in a session of its own in `command.pid`, and in `overlap` any process of
an earlier start that still runs.
"""

import json
import os
import subprocess
import sys
import time

if "-p" not in sys.argv and "app-server" not in sys.argv:
    print(json.dumps({"loggedIn": False}))
    sys.exit(0)


def noted(name):
    if not os.path.exists(name):
        return []
    with open(name) as f:
        return [int(line.split()[0]) for line in f]


def note(name, line):
    with open(name, "a") as f:
        f.write(f"{line}\n")


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


for earlier in filter(alive, noted("cli.pid") + noted("command.pid")):
    note("overlap", earlier)
command = subprocess.Popen(["sleep", "120"], start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
note("command.pid", command.pid)
note("cli.pid", f"{os.getpid()} {os.getppid()}")


def write(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


for raw in sys.stdin:
    message = json.loads(raw)
    if message.get("type") == "control_request":
        response = {"subtype": "success", "request_id": message["request_id"], "response": {}}
        write({"type": "control_response", "response": response})
    elif "method" in message and "id" in message and message["method"] != "turn/start":
        write({"id": message["id"], "result": {"thread": {"id": "t1", "turns": []}, "data": []}})
    elif message.get("type") == "user" or message.get("method") == "turn/start":
        note("turn", "started")
time.sleep(120)
