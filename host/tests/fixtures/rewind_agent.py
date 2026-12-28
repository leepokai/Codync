"""ACP fixture for rewinding a chat: it can reopen sessions (`session/load`), so a new session after a rewind is the
host's choice. A prompt with `WRITE <name>` writes that file in the working directory; one with HOLD ends only when
cancelled; one with SLOW answers after a second. Every reply is "Got: <the prompt's last line>".
Every request is appended to `requests.jsonl`."""
import json
import re
import sys
import threading
import time

from prompt_tags import check, unwrap

sessions = 0
held = {}


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def reply(rid, session, text):
    line = unwrap(check(text)).strip().splitlines()[-1]
    chunk = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"Got: {line}"}}
    send({"method": "session/update", "params": {"sessionId": session, "update": chunk}})
    send({"id": rid, "result": {"stopReason": "end_turn"}})


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    params = request.get("params", {})
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if "id" not in request:
        if method == "session/cancel":
            rid = held.pop(params.get("sessionId"), None)
            if rid is not None:
                send({"id": rid, "result": {"stopReason": "cancelled"}})
        continue
    if method == "initialize":
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}
    elif method == "session/new":
        sessions += 1
        result = {"sessionId": f"s{sessions}"}
    elif method == "session/load":
        result = {}
    elif method == "session/prompt":
        session = params["sessionId"]
        text = params["prompt"][0]["text"]
        for name in re.findall(r"WRITE ([\w.]+)", text):
            with open(name, "w", encoding="utf-8") as f:
                f.write(name)
        if "HOLD" in text:
            held[session] = request["id"]
            continue
        if "SLOW" in text:
            time.sleep(1)
        reply(request["id"], session, text)
        continue
    else:
        result = {}
    send({"id": request["id"], "result": result})
