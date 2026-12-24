"""ACP agent that compacts as Kimi Code 2.11.0 does (docs/upstream-agents/kimi-code.md): asked to, it says that it
started, ends the turn at once and goes on in the background. Until it is done it refuses every prompt as busy and takes
no notice of a cancel; stopped meanwhile, it has compacted nothing.

A file in its folder, which it takes, says how the compaction ends: `compacted` or `failed`. How often its session was
compacted is kept there too (`compactions`), as Kimi keeps its sessions on disk, and every reply tells it; `compacting`
appears once it answered the command. A prompt with `USAGE <n>` reports that many of a million tokens in use. Each request
is appended to `requests.jsonl`.
"""
import json
import os
import re
import sys
import threading
import time

BUSY = {
    "code": -32600,
    "message": "Invalid request: another turn is already in progress",
    "data": {"code": "turn.agent_busy"},
}
STARTED = "Context compaction started — it runs in the background and the compacted context applies once it finishes."
COMPLETED = "Compaction completed.\n- Messages compacted: 5\n- Tokens before: 14,528\n- Tokens after: 24,287"
SESSION = "s1"

writing = threading.Lock()
compacting = False


def send(value):
    with writing:
        print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(kind, **fields):
    send({"method": "session/update", "params": {"sessionId": SESSION, "update": {"sessionUpdate": kind, **fields}}})


def say(text, **message):
    """Its own words name no message; the model's do."""
    update("agent_message_chunk", content={"type": "text", "text": text}, **message)


def told(name):
    """Whether the file `name` is in its folder, which it takes."""
    try:
        os.remove(name)
    except FileNotFoundError:
        return False
    return True


def compactions():
    try:
        with open("compactions", encoding="utf-8") as kept:
            return int(kept.read())
    except FileNotFoundError:
        return 0


def watch():
    global compacting
    while True:
        if compacting and told("compacted"):
            count = compactions() + 1
            with open("compactions", "w", encoding="utf-8") as kept:
                kept.write(str(count))
            compacting = False
            say(COMPLETED)
        elif compacting and told("failed"):
            compacting = False
            say("Compaction cancelled.")
            say("Compaction failed: APIConnectionError: fetch failed")
        time.sleep(0.02)


threading.Thread(target=watch, daemon=True).start()

for line in sys.stdin:
    request = json.loads(line)
    method, params = request.get("method"), request.get("params", {})
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    result = {}
    if method == "initialize":
        result = {"protocolVersion": 1, "agentInfo": {"name": "Kimi Code CLI", "version": "2.11.0"},
                  "agentCapabilities": {"loadSession": True}}
    elif method == "session/new":
        result = {"sessionId": SESSION}
    elif method == "session/prompt":
        text = params["prompt"][0]["text"]
        result = {"stopReason": "end_turn"}
        if compacting:
            send({"id": request["id"], "error": BUSY})
            continue
        if text.startswith("/compact"):
            say(STARTED)
            send({"id": request["id"], "result": result})
            open("compacting", "w", encoding="utf-8").close()
            compacting = True
            continue
        used = re.search(r"USAGE (\d+)", text)
        if used:
            update("usage_update", used=int(used.group(1)), size=1000000)
        say(f"Heard after {compactions()} compactions.", messageId="msg_0_1")
    if "id" in request:
        send({"id": request["id"], "result": result})
    if method == "session/new":
        update("available_commands_update", availableCommands=[
            {"name": "compact", "description": "Compact the conversation context"}])
