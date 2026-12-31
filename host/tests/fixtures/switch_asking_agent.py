"""ACP agent that asks the user before it puts a session on another model, as Hermes does for a large conversation
(docs/upstream-agents/hermes.md): the switch waits for the answer to its `session/request_permission`, and fails once it is
declined, the session staying on the model it had. It asks while the file `asks` is in its folder, says nothing at all to
a switch while `silent` is, and switches at once otherwise. A session keeps its model and the prompts it heard in
sessions.json, across processes; a prompt answers with the model and how many it heard. It logs every request to
requests.jsonl."""

import json
import pathlib
import sys

MODELS = ["small", "big"]
STORE = pathlib.Path("sessions.json")
sessions = json.loads(STORE.read_text()) if STORE.exists() else {}
# The id of each question the user hasn't answered: the switch it holds up, its session and model.
asked = {}


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def save():
    STORE.write_text(json.dumps(sessions))


def options(sid):
    listed = [{"value": m, "name": m} for m in MODELS]
    return {"configOptions": [{"id": "model", "name": "Model", "category": "model", "type": "select",
                               "currentValue": sessions[sid]["model"], "options": listed}]}


def switch(rid, sid, model):
    sessions[sid]["model"] = model
    save()
    send({"id": rid, "result": options(sid)})


def ask(rid, sid, model):
    question = f"confirm-{rid}"
    asked[question] = (rid, sid, model)
    why = [{"type": "content", "content": {"type": "text", "text": "The next message re-reads the whole conversation."}}]
    tool = {"toolCallId": question, "title": f"Large context switch: {model}", "kind": "other", "status": "pending", "content": why}
    choices = [{"optionId": "allow_once", "name": "Switch anyway", "kind": "allow_once"},
               {"optionId": "deny", "name": "Cancel", "kind": "reject_once"}]
    send({"id": question, "method": "session/request_permission",
          "params": {"sessionId": sid, "toolCall": tool, "options": choices}})


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None and rid in asked:
        held, sid, model = asked.pop(rid)
        if message.get("result", {}).get("outcome", {}).get("optionId") == "allow_once":
            switch(held, sid, model)
        else:
            send({"id": held, "error": {"code": -32603, "message": "Internal error", "data": {"details": "model_switch_cancelled"}}})
        continue
    if method is None or rid is None:
        continue
    params = message.get("params", {})
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method == "session/new":
        sid = f"s{len(sessions) + 1}"
        sessions[sid] = {"model": "small", "heard": []}
        save()
        send({"id": rid, "result": {"sessionId": sid, **options(sid)}})
    elif method == "session/load" and params["sessionId"] in sessions:
        send({"id": rid, "result": options(params["sessionId"])})
    elif method == "session/set_config_option":
        sid, model = params["sessionId"], params["value"]
        if pathlib.Path("silent").exists():
            continue
        if pathlib.Path("asks").exists() and sessions[sid]["model"] != model:
            ask(rid, sid, model)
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
