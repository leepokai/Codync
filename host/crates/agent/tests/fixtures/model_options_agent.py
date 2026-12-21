"""Discovery fixture: two usable models, an advertised but unavailable one, and one whose
switch is never answered, after which the agent answers nothing."""
import json
import sys
model = "first"
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    requested = msg.get("params", {}).get("value")
    if requested == "hangs":
        break
    if requested == "unavailable":
        result = {"error": {"code": -32602, "message": "model not available"}}
    else:
        model = requested or model
        level = "high" if model == "second" else "medium"
        result = {"result": {"configOptions": [{"id": "effort", "type": "select", "category": "thought_level",
            "currentValue": level, "options": [{"value": "medium"}, {"value": "high"}]}]}}
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], **result}), flush=True)
sys.stdin.read()  # Stays up, as a stuck agent does, until it is stopped.
