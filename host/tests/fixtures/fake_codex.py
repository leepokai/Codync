#!/usr/bin/env python3
"""Minimal fake `codex app-server` (protocol v2) for testing Codync's native Codex adapter."""

import json
import os
import sys

LOG_PATH = os.environ.get("FAKE_CODEX_LOG")
SKILLS_FILE = os.environ.get("FAKE_CODEX_SKILLS_FILE")
NO_SKILLS_LIST = os.environ.get("FAKE_CODEX_NO_SKILLS_LIST") == "1"

thread_cwd = os.getcwd()
turn_seq = 0
pending_turn = None


def send(msg):
    print(json.dumps({"jsonrpc": "2.0", **msg}), flush=True)


def log_request(method, params):
    if not LOG_PATH:
        return
    with open(LOG_PATH, "a", encoding="utf-8") as f:
        f.write(json.dumps({"method": method, "params": params}) + "\n")


def read_skills():
    if not SKILLS_FILE or not os.path.exists(SKILLS_FILE):
        return []
    with open(SKILLS_FILE, "r", encoding="utf-8") as f:
        return json.load(f)


def finish_turn(turn_id, reply="ok"):
    send({
        "method": "item/completed",
        "params": {
            "threadId": "t1",
            "item": {"id": f"msg-{turn_id}", "type": "agentMessage", "text": reply},
        },
    })
    send({
        "method": "turn/completed",
        "params": {"threadId": "t1", "turn": {"id": turn_id, "status": "completed", "error": None}},
    })


for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    msg = json.loads(raw)
    method = msg.get("method")
    rid = msg.get("id")
    params = msg.get("params") or {}
    if method is None:
        continue
    log_request(method, params)
    if rid is None:
        continue

    if method == "initialize":
        send({"id": rid, "result": {}})
    elif method in ("thread/start", "thread/resume", "thread/fork"):
        if params.get("cwd"):
            thread_cwd = params["cwd"]
        send({
            "id": rid,
            "result": {
                "thread": {"id": "t1", "turns": []},
                "model": "mock-model",
                "approvalPolicy": "on-request",
                "sandbox": {"type": "workspaceWrite"},
            },
        })
    elif method == "model/list":
        send({"id": rid, "result": {"data": [{"id": "mock-model", "displayName": "Mock"}]}})
    elif method == "skills/list":
        if NO_SKILLS_LIST:
            send({"id": rid, "error": {"code": -32601, "message": "Method not found"}})
        else:
            cwds = params.get("cwds") or [thread_cwd]
            send({"id": rid, "result": {"data": [{"cwd": cwds[0], "skills": read_skills(), "errors": []}]}})
    elif method == "thread/compact/start":
        send({"id": rid, "result": {}})
        send({
            "method": "turn/completed",
            "params": {"threadId": "t1", "turn": {"id": "compact", "status": "completed", "error": None}},
        })
    elif method == "turn/start":
        turn_seq += 1
        turn_id = f"u{turn_seq}"
        send({"id": rid, "result": {"turn": {"id": turn_id}}})
        send({"method": "turn/started", "params": {"threadId": "t1", "turn": {"id": turn_id}}})
        first_text = ""
        for item in params.get("input", []):
            if item.get("type") == "text":
                first_text = item.get("text", "")
                break
        if first_text == "hold-for-steer":
            pending_turn = turn_id
            send({
                "method": "item/agentMessage/delta",
                "params": {"threadId": "t1", "itemId": f"msg-{turn_id}", "delta": "waiting"},
            })
        else:
            finish_turn(turn_id)
            if first_text == "trigger-skills-changed":
                send({"method": "skills/changed", "params": {}})
    elif method == "turn/steer":
        send({"id": rid, "result": {}})
        if pending_turn is not None:
            turn_id = pending_turn
            pending_turn = None
            finish_turn(turn_id)
    else:
        send({"id": rid, "result": {}})
