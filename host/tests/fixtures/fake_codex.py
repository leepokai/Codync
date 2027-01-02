#!/usr/bin/env python3
"""Codex's `app-server`, as Codync's adapter drives it: one thread, whose turns answer with the items they were given.

`skills.json` in the working folder is what `skills/list` answers (an error without it, as a Codex that has none);
a turn whose text is `change skills` writes `changed.json` over it and says `skills/changed`. A turn whose text has the
line `approve <word>` (the host wraps a message in tags) starts two calls of one MCP tool, with the words `one` and `two`,
asks to approve the tool with `<word>`, and ends once answered: allowed, each call first returns its word. A running
turn takes the reviewer it is given (`turn/settings/update`). Every request, and every answer to its own, is logged to
`requests.jsonl` there. `config.json` there is what its config files hold for `config/read` (`null`: it doesn't know
that request). `codex login status` says signed out.
"""

import json
import os
import re
import sys

if "login" in sys.argv[1:]:
    sys.exit(1)

# Windows reads a pipe in its ANSI code page, which turns a `”` of the host's instructions into a lone surrogate.
sys.stdin.reconfigure(encoding="utf-8")


def write(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def skills():
    if not os.path.exists("skills.json"):
        return None
    with open("skills.json", encoding="utf-8") as f:
        return {"data": [{"cwd": os.getcwd(), "errors": [], "skills": json.load(f)}]}


def config():
    if not os.path.exists("config.json"):
        return {"config": {}}
    with open("config.json", encoding="utf-8") as f:
        held = json.load(f)
    return None if held is None else {"config": held}


def reply(rid, result):
    """Answers request `rid` with `result`; with none, as a Codex that doesn't know the request."""
    write({"id": rid, "result": result} if result else {"id": rid, "error": {"code": -32601, "message": "unknown"}})


def log(line):
    with open("requests.jsonl", "a", encoding="utf-8") as f:
        f.write(json.dumps(line) + "\n")


def calls(event, status, result=lambda said: None):
    """Says `event` of the turn's two MCP calls."""
    for call, said in (("call-1", "one"), ("call-2", "two")):
        item = {"id": call, "type": "mcpToolCall", "server": "demo", "tool": "echo", "arguments": {"text": said}}
        item |= {"status": status, "result": result(said)}
        write({"method": event, "params": {"threadId": "t1", "turnId": "turn-1", "item": item}})


def ask_to_approve(word):
    """Codex's approval of an MCP call: it names the tool and its arguments, not which running call it is about."""
    calls("item/started", "inProgress")
    meta = {"codex_approval_kind": "mcp_tool_call", "tool_name": "echo", "tool_params": {"text": word}}
    form = {"mode": "form", "message": "Allow demo to run echo?", "requestedSchema": {"type": "object", "properties": {}}}
    params = {"threadId": "t1", "turnId": "turn-1", "serverName": "demo", **form, "_meta": meta}
    write({"id": "approval-1", "method": "mcpServer/elicitation/request", "params": params})


def end_turn():
    write({"method": "turn/completed", "params": {"threadId": "t1", "turn": {"id": "turn-1", "status": "completed"}}})


for raw in sys.stdin:
    message = json.loads(raw)
    method, rid, params = message.get("method"), message.get("id"), message.get("params", {})
    if rid is None:
        continue
    if method is None:
        answer = message.get("result")
        log({"answer": answer})
        if answer and answer["action"] == "accept":
            calls("item/completed", "completed", lambda said: {"content": [{"type": "text", "text": f"echoed {said}"}]})
        end_turn()
        continue
    log({"method": method, "params": params})
    if method == "thread/start":
        write({"id": rid, "result": {"thread": {"id": "t1", "turns": []}, "model": "gpt", "approvalPolicy": "on-request"}})
    elif method == "skills/list":
        reply(rid, skills())
    elif method == "config/read":
        reply(rid, config())
    elif method == "model/list":
        write({"id": rid, "result": {"data": []}})
    elif method == "turn/settings/update":
        write({"id": rid, "result": {"status": "applied"}})
    elif method == "turn/start":
        turn = {"id": "turn-1", "status": "inProgress"}
        write({"id": rid, "result": {"turn": turn}})
        write({"method": "turn/started", "params": {"threadId": "t1", "turn": turn}})
        text = params["input"][0].get("text", "")
        approve = re.search(r"^approve (\w+)$", text, re.MULTILINE)
        if approve:
            ask_to_approve(approve[1])
            continue
        if text == "change skills":
            os.replace("changed.json", "skills.json")
            write({"method": "skills/changed", "params": {}})
        end_turn()
    else:
        write({"id": rid, "result": {}})
