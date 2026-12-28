"""ACP agent that stops like Kilo (docs/upstream-agents/kilo.md): a prompt saying "HOLD-THIS" that is cancelled before its
first word is over, but never answered; `session/list` says when the session last took a message. Any other prompt
answers "Got it". Requests are logged to requests.jsonl."""

import json
import sys
import time
from datetime import datetime, timezone

SID = "s1"
updated = "2020-01-01T00:00:00.000Z"


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


with open("requests.jsonl", "a") as log:
    for line in sys.stdin:
        message = json.loads(line)
        log.write(line)
        log.flush()
        method = message["method"]
        if method == "initialize":
            info = {"name": "Kilo", "version": "7.8.40"}
            send({"id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}, "agentInfo": info}})
        elif method == "session/prompt":
            # Python before 3.13 reads Windows' clock up to 20 ms behind the host, which Kilo's runtime doesn't.
            time.sleep(0.05)
            updated = datetime.now(timezone.utc).isoformat(timespec="milliseconds")
            if "HOLD-THIS" in message["params"]["prompt"][0]["text"]:
                continue
            update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Got it"}}
            send({"method": "session/update", "params": {"sessionId": SID, "update": update}})
            send({"id": message["id"], "result": {"stopReason": "end_turn"}})
        elif method == "session/list":
            listed = [{"sessionId": SID, "cwd": message["params"]["cwd"], "updatedAt": updated}]
            send({"id": message["id"], "result": {"sessions": listed}})
        elif "id" in message:
            send({"id": message["id"], "result": {"sessionId": SID}})
