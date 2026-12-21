#!/usr/bin/env python3
"""Codex's `app-server`, as Codync's adapter drives it: one thread, whose turns answer with the items they were given.

`skills.json` in the working folder is what `skills/list` answers (an error without it, as a Codex that has none);
a turn whose text is `change skills` writes `changed.json` over it and says `skills/changed`. Every request is logged to
`requests.jsonl` there. `codex login status` says signed out.
"""

import json
import os
import sys

if "login" in sys.argv[1:]:
    sys.exit(1)


def write(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def skills():
    if not os.path.exists("skills.json"):
        return None
    with open("skills.json", encoding="utf-8") as f:
        return {"data": [{"cwd": os.getcwd(), "errors": [], "skills": json.load(f)}]}


for raw in sys.stdin:
    message = json.loads(raw)
    method, rid, params = message.get("method"), message.get("id"), message.get("params", {})
    if rid is None:
        continue
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if method in ("thread/start", "thread/fork"):
        write({"id": rid, "result": {"thread": {"id": "t1", "turns": []}, "model": "gpt", "approvalPolicy": "on-request"}})
    elif method == "skills/list":
        listed = skills()
        write({"id": rid, "result": listed} if listed else {"id": rid, "error": {"code": -32601, "message": "unknown"}})
    elif method == "model/list":
        write({"id": rid, "result": {"data": []}})
    elif method == "turn/start":
        turn = {"id": "turn-1", "status": "inProgress"}
        write({"id": rid, "result": {"turn": turn}})
        write({"method": "turn/started", "params": {"threadId": "t1", "turn": turn}})
        if params["input"][0].get("text") == "change skills":
            os.replace("changed.json", "skills.json")
            write({"method": "skills/changed", "params": {}})
        write({"method": "turn/completed", "params": {"threadId": "t1", "turn": {**turn, "status": "completed"}}})
    else:
        write({"id": rid, "result": {}})
