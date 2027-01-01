"""ACP agent that asks the user before it puts a session on another model, as Hermes does for a large conversation
(docs/upstream-agents/hermes.md): the switch waits for the answer to its `session/request_permission`, and fails once it is
declined, the session staying on the model it had. Files in its folder (the one it is given, else the one it starts in) say
how it behaves:

- `asks`: it asks before a switch; without it, it switches at once.
- `silent`: it never answers a switch.
- `reports`: before it answers a switch, it says in a turn of its own what its background work found.
- `replays`: it asks something of a session's past before it answers `session/load`.
- `forgets`: it can't load a session again.

A session keeps its model and the prompts it heard in sessions.json, across processes; a prompt answers with the model and
how many it heard. It logs every request, and the answer to what it asked of the past, to requests.jsonl."""

import json
import os
import pathlib
import sys
from functools import partial

if len(sys.argv) > 1:
    os.chdir(sys.argv[1])
MODELS = ["small", "big"]
STORE = pathlib.Path("sessions.json")
sessions = json.loads(STORE.read_text()) if STORE.exists() else {}
# What it does with the answer to each question the user hasn't answered.
asked = {}


def does(how):
    return pathlib.Path(how).exists()


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def log(method, params):
    with open("requests.jsonl", "a", encoding="utf-8") as requests:
        requests.write(json.dumps({"method": method, "params": params}) + "\n")


def save():
    STORE.write_text(json.dumps(sessions))


def options(sid):
    listed = [{"value": m, "name": m} for m in MODELS]
    return {"configOptions": [{"id": "model", "name": "Model", "category": "model", "type": "select",
                               "currentValue": sessions[sid]["model"], "options": listed}]}


def report(sid):
    for update in [{"sessionUpdate": "async_task_spawned", "asyncTaskId": "own", "taskType": "turn", "name": "own"},
                   {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "The walnuts are in."}},
                   {"sessionUpdate": "async_task_state_update", "asyncTaskId": "own", "state": "completed"}]:
        send({"method": "session/update", "params": {"sessionId": sid, "update": update}})


def switch(rid, sid, model):
    if does("reports"):
        report(sid)
    sessions[sid]["model"] = model
    save()
    send({"id": rid, "result": options(sid)})


def switch_if(allowed, rid, sid, model):
    if allowed:
        switch(rid, sid, model)
    else:
        send({"id": rid, "error": {"code": -32603, "message": "Internal error", "data": {"details": "model_switch_cancelled"}}})


def loaded(allowed, rid, sid):
    log("replayed", {"allowed": allowed})
    send({"id": rid, "result": options(sid)})


def ask(rid, sid, title, then):
    question = f"confirm-{rid}"
    asked[question] = then
    why = [{"type": "content", "content": {"type": "text", "text": "The next message re-reads the whole conversation."}}]
    tool = {"toolCallId": question, "title": title, "kind": "other", "status": "pending", "content": why}
    choices = [{"optionId": "allow_once", "name": "Switch anyway", "kind": "allow_once"},
               {"optionId": "deny", "name": "Cancel", "kind": "reject_once"}]
    send({"id": question, "method": "session/request_permission",
          "params": {"sessionId": sid, "toolCall": tool, "options": choices}})


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None and rid in asked:
        asked.pop(rid)(message.get("result", {}).get("outcome", {}).get("optionId") == "allow_once")
        continue
    if method is None or rid is None:
        continue
    params = message.get("params", {})
    log(method, params)
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": not does("forgets")}}})
    elif method == "session/new":
        sid = f"s{len(sessions) + 1}"
        sessions[sid] = {"model": "small", "heard": []}
        save()
        send({"id": rid, "result": {"sessionId": sid, **options(sid)}})
    elif method == "session/load" and params["sessionId"] in sessions:
        sid = params["sessionId"]
        if does("replays"):
            ask(rid, sid, "Run a command of the past", partial(loaded, rid=rid, sid=sid))
        else:
            send({"id": rid, "result": options(sid)})
    elif method == "session/set_config_option":
        sid, model = params["sessionId"], params["value"]
        if does("silent"):
            continue
        if does("asks") and sessions[sid]["model"] != model:
            ask(rid, sid, f"Large context switch: {model}", partial(switch_if, rid=rid, sid=sid, model=model))
        else:
            switch(rid, sid, model)
    elif method == "session/prompt":
        sid = params["sessionId"]
        sessions[sid]["heard"].append(params["prompt"][0]["text"])
        save()
        text = f"on {sessions[sid]['model']}, {len(sessions[sid]['heard'])} heard"
        update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}
        send({"method": "session/update", "params": {"sessionId": sid, "update": update}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    else:
        send({"id": rid, "error": {"code": -32601, "message": f"Method not found: {method}"}})
