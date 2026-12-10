"""ACP fixture recording how a bot's instructions and compactions reach it.

`standard` advertises ACP `systemPrompt`; `reporting` reports compactions with `compaction_update`; `silent` only
shows them in `usage_update`; `listing` lists a `/compress` command (as Qwen Code does), which compacts showing it only in `usage_update`; `quiet` lists it too but shows nothing of its compaction until the next prompt's usage; `flaky` resumes sessions and fails its first prompt ever (across restarts), as a rate limit does; `codex` and `claude` answer `initialize` the way those adapters do, so the host asks
them to compact; `claude` also lists Claude's modes, every session opening (or loaded again) in Default. A prompt containing COMPACT_NOW, or one that is a `/compact` command, compacts; one containing
`USAGE <n>` (optionally `SIZE <m>`) reports that much context in use; one containing HOLD ends only once a `release`
file appears in the working directory (and takes it), or exits with its parent (a background job that quotes the chat
never gets one). Every request is appended to `requests.jsonl` in the working directory.
"""
import json
import os
import re
import sys
import time

mode = sys.argv[1] if len(sys.argv) > 1 else "reporting"
parent = os.getppid()
sessions = 0
compactions = 0


def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(session, value):
    send({"method": "session/update", "params": {"sessionId": session, "update": value}})


def compact(session):
    global compactions
    compactions += 1
    cid = f"c{compactions}"
    update(session, {"sessionUpdate": "compaction_update", "compactionId": cid, "status": "in_progress"})
    completed = {"sessionUpdate": "compaction_update", "compactionId": cid, "status": "completed"}
    if mode == "claude":
        completed["summary"] = [{"type": "text", "text": f"Summary {compactions}: the user is planning a trip."}]
    update(session, completed)
    update(session, {"sessionUpdate": "usage_update", "used": 20000, "size": 1000000})


def modes():
    """Claude's modes, as a session opens in them: Default, with Bypass to switch to."""
    available = [{"id": "default", "name": "Default"}, {"id": "bypassPermissions", "name": "Bypass permissions"}]
    return {"currentModeId": "default", "availableModes": available}


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    params = request.get("params", {})
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if method == "initialize":
        capabilities = {"loadSession": mode in ("claude", "flaky"), "sessionCapabilities": {}}
        if mode == "standard":
            capabilities["sessionCapabilities"]["systemPrompt"] = {}
        if mode == "claude":
            capabilities["_meta"] = {"claudeCode": {}}
        result = {"protocolVersion": 1, "agentCapabilities": capabilities}
        if mode == "codex":
            result["agentInfo"] = {"name": "codync-codex", "version": "0"}
    elif method == "session/new":
        sessions += 1
        result = {"sessionId": f"s{sessions}"}
        if mode == "claude":
            result["modes"] = modes()
    elif method == "session/load":
        # Claude's adapter loads a session by starting Claude Code again, which opens in its default mode.
        result = {"modes": modes()} if mode == "claude" else {}
    elif method == "session/prompt":
        session = params["sessionId"]
        text = params["prompt"][0]["text"]
        if mode == "flaky" and not os.path.exists("failed"):
            open("failed", "w").close()
            send({"id": request["id"], "error": {"code": -32000, "message": "rate limited"}})
            continue
        if mode in ("listing", "quiet") and text.startswith("/compress"):
            if mode == "listing":
                update(session, {"sessionUpdate": "usage_update", "used": 20000, "size": 1000000})
            send({"id": request["id"], "result": {"stopReason": "end_turn"}})
            continue
        if text.startswith("/compact") or ("COMPACT_NOW" in text and mode != "silent"):
            compact(session)
            if text.startswith("/compact"):
                send({"id": request["id"], "result": {"stopReason": "end_turn"}})
                continue
        usage = re.search(r"USAGE (\d+)", text)
        if usage:
            size = re.search(r"SIZE (\d+)", text)
            update(session, {"sessionUpdate": "usage_update", "used": int(usage.group(1)),
                             "size": int(size.group(1)) if size else 200000})
        if "HOLD" in text:
            while not os.path.exists("release"):
                if os.getppid() != parent:
                    sys.exit()
                time.sleep(0.05)
            os.remove("release")
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}})
        result = {"stopReason": "end_turn"}
    else:
        result = {}
    if "id" in request:
        send({"id": request["id"], "result": result})
    if method == "session/new" and mode in ("listing", "quiet"):
        update(result["sessionId"], {"sessionUpdate": "available_commands_update", "availableCommands": [
            {"name": "about", "description": "Show version info"},
            {"name": "compress", "description": "Compresses the context by replacing it with a summary"}]})
