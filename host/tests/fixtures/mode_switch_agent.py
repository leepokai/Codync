"""ACP agent whose turns work in one of Claude's modes. A prompt with `WORK` runs a command until it is cancelled or
`release` is in its folder, one with `THINK` waits the same way without a word; any other answers at once. Every reply
ends with the mode the turn worked in. `keeps`: it refuses another mode while a turn runs. `ends`: a cancelled turn ends
as if it had finished. `builds`: as Cline does, it works in the mode its first turn began with until its provider is
picked again. Every request is logged to `requests.jsonl`."""

import json
import pathlib
import sys
import threading

FLAGS = sys.argv[1:]
MODES = [{"id": m, "name": n} for m, n in (("default", "Manual"), ("acceptEdits", "Accept edits"), ("auto", "Auto"))]
mode = {"s1": "default"}
built = {}
cancelled = threading.Event()
running = threading.Event()
lock = threading.Lock()


def send(value):
    with lock:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", **value}) + "\n")
        sys.stdout.flush()


def update(value):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": value}})


def options():
    modes = [{"value": m["id"], "name": m["name"]} for m in MODES]
    return [
        {"id": "provider", "type": "select", "category": "_provider", "currentValue": "p", "options": [{"value": "p", "name": "P"}]},
        {"id": "mode", "type": "select", "category": "mode", "currentValue": mode["s1"], "options": modes},
    ]


def turn(request, text):
    worked = "WORK" in text
    if worked:
        update({"sessionUpdate": "tool_call", "toolCallId": f"c{request}", "title": "make", "status": "in_progress"})
    while (worked or "THINK" in text) and not cancelled.wait(0.01) and not pathlib.Path("release").exists():
        pass
    running.clear()
    if cancelled.is_set() and "ends" not in FLAGS:
        send({"id": request, "result": {"stopReason": "cancelled"}})
        return
    if worked:
        update({"sessionUpdate": "tool_call_update", "toolCallId": f"c{request}", "status": "completed"})
    said = {"type": "text", "text": f"finished in {built.get('s1', mode['s1'])}"}
    update({"sessionUpdate": "agent_message_chunk", "content": said})
    send({"id": request, "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    message = json.loads(line)
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({**message, "inTurn": running.is_set()}) + "\n")
    method, params = message.get("method"), message.get("params") or {}
    if method == "session/cancel":
        cancelled.set()
    if "id" not in message or method is None:
        continue
    if method == "initialize":
        send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}})
    elif method in ("session/new", "session/load"):
        listed = {"currentModeId": mode["s1"], "availableModes": MODES}
        opened = {"configOptions": options()} if "builds" in FLAGS else {"modes": listed}
        send({"id": message["id"], "result": {"sessionId": "s1", **opened}})
    elif method == "session/set_config_option":
        if params["configId"] == "mode":
            mode["s1"] = params["value"]
        else:
            built.clear()
        send({"id": message["id"], "result": {"configOptions": options()}})
    elif method == "session/set_mode" and running.is_set() and "keeps" in FLAGS:
        send({"id": message["id"], "error": {"code": -32600, "message": "not while a turn runs"}})
    elif method == "session/set_mode":
        mode["s1"] = params["modeId"]
        send({"id": message["id"], "result": {}})
    elif method == "session/prompt":
        if "builds" in FLAGS:
            built.setdefault("s1", mode["s1"])
        cancelled.clear()
        running.set()
        said = "\n".join(block.get("text", "") for block in params["prompt"])
        threading.Thread(target=turn, args=(message["id"], said), daemon=True).start()
    else:
        send({"id": message["id"], "error": {"code": -32601, "message": "not supported"}})
