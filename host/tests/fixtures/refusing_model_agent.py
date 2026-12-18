"""ACP agent that lists one model, `current-a`, as a `model` config option and refuses any other (as an agent does
for a model it dropped); a prompt answers "on <model>", the session's model then."""

import json
import sys

model = "current-a"


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def options():
    listed = [{"value": "current-a", "name": "Current A"}]
    return {"configOptions": [{"id": "model", "name": "Model", "category": "model", "type": "select",
                               "currentValue": model, "options": listed}]}


for line in sys.stdin:
    message = json.loads(line)
    method, rid = message.get("method"), message.get("id")
    if method is None or rid is None:
        continue
    params = message.get("params", {})
    if method == "initialize":
        send({"id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": False}}})
    elif method == "session/new":
        send({"id": rid, "result": {"sessionId": "s1", **options()}})
    elif method == "session/set_config_option" and params.get("value") != "current-a":
        send({"id": rid, "error": {"code": -32602, "message": f"invalid model: {params.get('value')}"}})
    elif method == "session/set_config_option":
        model = params["value"]
        send({"id": rid, "result": options()})
    elif method == "session/prompt":
        update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"on {model}"}}
        send({"method": "session/update", "params": {"sessionId": "s1", "update": update}})
        send({"id": rid, "result": {"stopReason": "end_turn"}})
    else:
        send({"id": rid, "result": {}})
