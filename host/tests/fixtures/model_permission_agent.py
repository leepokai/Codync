"""Like Hermes on a large resumed session, wait for permission before answering the model switch."""
import json
import sys

switch = json.loads(sys.stdin.readline())
print(json.dumps({"jsonrpc": "2.0", "id": switch["method"], "method": "session/request_permission",
                  "params": {"sessionId": switch["params"]["sessionId"],
                             "toolCall": {"toolCallId": "switch", "title": "Switch model?"},
                             "options": [{"optionId": "cancel", "kind": "reject_once", "name": "Cancel"}]}}),
      flush=True)
sys.stdin.readline()
