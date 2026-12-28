"""ACP fixture recording how a bot's instructions and compactions reach it.

`standard` advertises ACP `systemPrompt`; `reporting` reports compactions with `compaction_update`; `silent` only
shows them in `usage_update`; `listing` lists a `/compress` command (as Qwen Code does), which compacts showing it only in `usage_update`; `quiet` lists it too but shows nothing of its compaction until the next prompt's usage; `flaky` resumes sessions and fails its first prompt ever (across restarts), as a rate limit does; `resuming` only resumes
sessions, as an agent that loads its MCP tools upfront and can reopen its session does; `codex` and `claude` answer `initialize` the way those adapters do, so the host asks
them to compact. A prompt containing COMPACT_NOW, or one that is a `/compact` command, compacts; one containing
`USAGE <n>` (optionally `SIZE <m>`) reports that much context in use; one containing `WROTE 5m` or `WROTE 1h` has the
turn's usage say its cache writes were for that time, as Codync's adapter passes on what Claude Code says; one containing
THRASH fails as Claude Code does when its context fills up again right after each compaction; one containing
HOLD ends only once a `release` file appears in the working directory (and takes it), or exits with its parent (a
background job that quotes the chat never gets one). A `compact` file there has it compact its last session by itself,
whatever runs (and takes it).
Every request is appended to `requests.jsonl` in the working directory.
"""
import json
import os
import re
import sys
import threading
import time

mode = sys.argv[1] if len(sys.argv) > 1 else "reporting"
parent = os.getppid()
sessions = 0
compactions = 0
latest = None
writing = threading.Lock()


def send(value):
    with writing:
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
    # Claude Code measures its context only when the model is next called: its compaction's turn reports no use.
    if mode != "claude":
        update(session, {"sessionUpdate": "usage_update", "used": 20000, "size": 1000000})


def compact_when_told():
    while True:
        if latest and os.path.exists("compact"):
            os.remove("compact")
            compact(latest)
        time.sleep(0.05)


threading.Thread(target=compact_when_told, daemon=True).start()

for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    params = request.get("params", {})
    latest = params.get("sessionId", latest)
    with open("requests.jsonl", "a", encoding="utf-8") as log:
        log.write(json.dumps({"method": method, "params": params}) + "\n")
    if method == "initialize":
        capabilities = {"loadSession": mode in ("claude", "flaky", "resuming"), "sessionCapabilities": {}}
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
    elif method == "session/load":
        result = {}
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
        if "THRASH" in text:
            send({"id": request["id"], "error": {"code": -32603, "message": "Autocompact is thrashing: the context "
                  "refilled to the limit within 3 turns of the previous compact, 3 times in a row. A file being read or "
                  "a tool output is likely too large for the context window."}})
            continue
        if "HOLD" in text:
            while not os.path.exists("release"):
                if os.getppid() != parent:
                    sys.exit()
                time.sleep(0.05)
            os.remove("release")
        update(session, {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "ok"}})
        result = {"stopReason": "end_turn"}
        wrote = re.search(r"WROTE (5m|1h)", text)
        if wrote:
            result["usage"] = {"inputTokens": 3, "cachedReadTokens": 0, "cachedWriteTokens": 900, "outputTokens": 5,
                               "totalTokens": 908, "_meta": {"cacheWrites": {"5m": 0, "1h": 0, wrote.group(1): 900}}}
    else:
        result = {}
    if "id" in request:
        send({"id": request["id"], "result": result})
    if method == "session/new" and mode in ("listing", "quiet"):
        update(result["sessionId"], {"sessionUpdate": "available_commands_update", "availableCommands": [
            {"name": "about", "description": "Show version info"},
            {"name": "compress", "description": "Compresses the context by replacing it with a summary"}]})
