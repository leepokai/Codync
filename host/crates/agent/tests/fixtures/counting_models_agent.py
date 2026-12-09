"""Discovery fixture: counts the session's model switches in `COUNT_FILE`, so a scan regression test can tell how many the host sent."""
import json
import os
import sys

switches = 0
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    if msg.get("method") == "session/set_config_option":
        switches += 1
        path = os.environ.get("COUNT_FILE")
        if path:
            with open(path, "w") as f:
                f.write(str(switches))
    result = {"result": {"configOptions": [{"id": "effort", "type": "select", "category": "thought_level",
        "currentValue": "high", "options": [{"value": "medium"}, {"value": "high"}]}]}}
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], **result}), flush=True)
